//! The 3D surface LUT and outline post-process pass (Pixel Vista roadmap
//! step 46, spec §1.2, §3.1 and §3.4).
//!
//! Runs in `Core3dSystems::PostProcess` before `tonemapping`:
//! - Skips pixels with `ID == 0` (sky / no surface), writing transparent
//!   `"Void Ink"` so effects composite (step 48) can place the sky behind them
//!   and SURFACE captures ignore empty pixels.
//! - Quantises every `ID != 0` pixel through the active [`LightMode`]'s 64³
//!   OKLab palette LUT ([`PaletteLut`]).
//! - Draws 1 px ID and depth (> 3% of distance, PLACEHOLDER) outlines on the
//!   inner side of the nearer surface: 2 ramp steps darker under 200 m, haze
//!   steps between 200 m and 5 km, and none past 5 km. A depth edge is
//!   measured from the plane through the pixel and its opposite neighbour, so
//!   flat ground at a grazing angle, whose depth grows fast from row to row,
//!   is not outlined.
//!
//! [`apply_surface_post`] implements the exact same pass on CPU buffers so
//! outlines, distance tiers, and `palette_check.py --strict-mode` compliance
//! can be verified headless on real slice terrain.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::FullscreenShader;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId,
    Canonical, ColorTargetState, ColorWrites, FragmentState, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    ShaderStages, ShaderType, Specializer, SpecializerKey, TextureFormat, TextureSampleType,
    UniformBuffer, Variants,
};
use bevy::render::renderer::{RenderContext, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use std::path::{Path, PathBuf};

use super::id_pass::PixelVistaSurfacePass;
use super::surface::{SurfaceLighting, SurfacePaletteGpu, SURFACE_ID_SKY};
use super::targets::PixelVistaTargets;
use crate::render::palette::{LightMode, Palette, PaletteLut};

/// Embedded path for the surface post-process shader.
pub const SURFACE_POST_SHADER_PATH: &str = "varif_bevy/view3d/surface_post.wesl";

/// The surface post-process shader source.
pub const SURFACE_POST_SHADER_SOURCE: &str = include_str!("surface_post.wesl");

/// Depth jump, as a share of distance beyond where the surface through the
/// pixel would put its neighbour, that triggers a depth outline (spec §3.4:
/// 3%, PLACEHOLDER).
pub const DEPTH_EDGE_THRESHOLD: f32 = 0.03;

/// Distance past which outlines switch from 2 ramp steps darker to the first
/// haze step (spec §3.4: 200 m).
pub const OUTLINE_HAZE_DISTANCE: f32 = 200.0;

/// Distance past which haze outlines move to the second haze step (PLACEHOLDER).
pub const OUTLINE_HAZE_FAR_DISTANCE: f32 = 1500.0;

/// Distance past which no outlines are drawn (spec §3.4: 5 km).
pub const OUTLINE_FADE_DISTANCE: f32 = 5000.0;

/// Registers the surface LUT + outline pass in the render app (no-op in
/// headless tests without `RenderApp`).
pub(crate) fn build_post_pass(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(SURFACE_POST_SHADER_PATH),
            SURFACE_POST_SHADER_SOURCE.as_bytes(),
        );

    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };

    render_app
        .add_systems(RenderStartup, init_surface_post_pipeline)
        .add_systems(
            Render,
            prepare_surface_post_pipelines.in_set(RenderSystems::Prepare),
        )
        .add_systems(
            Core3d,
            surface_post_pass
                .in_set(Core3dSystems::PostProcess)
                .in_set(SurfacePostSet)
                .before(tonemapping),
        );
}

/// The surface LUT + outline pass, for passes that run after it (the
/// effects composite, step 48).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SurfacePostSet;

#[derive(Clone, Copy, ShaderType)]
struct SurfacePostUniform {
    view_from_clip: Mat4,
    depth_threshold: f32,
    haze_distance: f32,
    haze_far_distance: f32,
    fade_distance: f32,
    haze_near_index: u32,
    haze_far_index: u32,
    sky_index: u32,
    _pad: u32,
}

#[derive(Resource)]
struct SurfacePostPipeline {
    layout: BindGroupLayoutDescriptor,
    variants: Variants<RenderPipeline, SurfacePostSpecializer>,
}

struct SurfacePostSpecializer;

#[derive(Clone, Copy, PartialEq, Eq, Hash, SpecializerKey)]
struct SurfacePostKey {
    target_format: TextureFormat,
}

impl Specializer<RenderPipeline> for SurfacePostSpecializer {
    type Key = SurfacePostKey;

    fn specialize(
        &self,
        key: Self::Key,
        descriptor: &mut RenderPipelineDescriptor,
    ) -> Result<Canonical<Self::Key>, BevyError> {
        let fragment = descriptor.fragment_mut()?;
        fragment.set_target(
            0,
            ColorTargetState {
                format: key.target_format,
                blend: None,
                write_mask: ColorWrites::ALL,
            },
        );
        Ok(key)
    }
}

#[derive(Component)]
struct SurfacePostPipelineId(CachedRenderPipelineId);

fn init_surface_post_pipeline(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fullscreen_shader: Res<FullscreenShader>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_surface_post_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Uint),
                texture_2d(TextureSampleType::Depth),
                texture_2d(TextureSampleType::Uint),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Uint),
                uniform_buffer::<SurfacePostUniform>(false),
            ),
        ),
    );
    let shader = asset_server.load(format!("embedded://{SURFACE_POST_SHADER_PATH}"));
    let desc = RenderPipelineDescriptor {
        label: Some("pixel_vista_surface_post_pipeline".into()),
        layout: vec![layout.clone()],
        vertex: fullscreen_shader.to_vertex_state(),
        fragment: Some(FragmentState {
            shader,
            entry_point: Some("fragment".into()),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    };
    commands.insert_resource(SurfacePostPipeline {
        layout,
        variants: Variants::new(SurfacePostSpecializer, desc),
    });
}

fn prepare_surface_post_pipelines(
    mut commands: Commands,
    pipeline_cache: Res<PipelineCache>,
    mut pipeline: ResMut<SurfacePostPipeline>,
    views: Query<(Entity, &ExtractedView), With<PixelVistaSurfacePass>>,
) -> Result<(), BevyError> {
    for (entity, view) in &views {
        let id = pipeline.variants.specialize(
            &pipeline_cache,
            SurfacePostKey {
                target_format: view.target_format,
            },
        )?;
        commands.entity(entity).insert(SurfacePostPipelineId(id));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn surface_post_pass(
    view: ViewQuery<
        (
            &ExtractedView,
            &ViewTarget,
            &ViewPrepassTextures,
            &SurfacePostPipelineId,
        ),
        With<PixelVistaSurfacePass>,
    >,
    targets: Option<Res<PixelVistaTargets>>,
    palette_gpu: Option<Res<SurfacePaletteGpu>>,
    lighting: Option<Res<SurfaceLighting>>,
    gpu_images: Res<RenderAssets<GpuImage>>,
    pipeline: Res<SurfacePostPipeline>,
    pipeline_cache: Res<PipelineCache>,
    render_queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let (extracted_view, view_target, prepass_textures, pipeline_id) = view.into_inner();

    let (Some(targets), Some(palette_gpu)) = (targets, palette_gpu) else {
        return;
    };
    let Some(render_pipeline) = pipeline_cache.get_render_pipeline(pipeline_id.0) else {
        return;
    };
    let Some(depth_view) = prepass_textures.depth_only_view() else {
        return;
    };
    let mode = lighting.map_or(LightMode::Day, |l| l.mode);
    let (Some(id_img), Some(lut_img), Some(swatch_img), Some(shift_img)) = (
        gpu_images.get(&targets.id),
        gpu_images.get(palette_gpu.lut_for(mode)),
        gpu_images.get(&palette_gpu.swatches),
        gpu_images.get(&palette_gpu.outline_shifts),
    ) else {
        return;
    };

    let is_ortho = (extracted_view.clip_from_view.w_axis.w - 1.0).abs() < 1e-4;
    let (depth_threshold, haze_distance, haze_far_distance, fade_distance) = if is_ortho {
        (1.0, 1e9, 1e9, 1e9)
    } else {
        (
            DEPTH_EDGE_THRESHOLD,
            OUTLINE_HAZE_DISTANCE,
            OUTLINE_HAZE_FAR_DISTANCE,
            OUTLINE_FADE_DISTANCE,
        )
    };
    let mut uniform = UniformBuffer::from(SurfacePostUniform {
        view_from_clip: extracted_view.clip_from_view.inverse(),
        depth_threshold,
        haze_distance,
        haze_far_distance,
        fade_distance,
        haze_near_index: u32::from(palette_gpu.haze_near_index),
        haze_far_index: u32::from(palette_gpu.haze_far_index),
        sky_index: u32::from(palette_gpu.sky_index),
        _pad: 0,
    });
    uniform.write_buffer(ctx.render_device(), &render_queue);
    let Some(uniform_binding) = uniform.binding() else {
        return;
    };

    let post_process = view_target.post_process_write();
    let bind_group = ctx.render_device().create_bind_group(
        "pixel_vista_surface_post_bind_group",
        &pipeline_cache.get_bind_group_layout(&pipeline.layout),
        &BindGroupEntries::sequential((
            post_process.source,
            &id_img.texture_view,
            depth_view,
            &lut_img.texture_view,
            &swatch_img.texture_view,
            &shift_img.texture_view,
            uniform_binding,
        )),
    );

    let pass_descriptor = RenderPassDescriptor {
        label: Some("pixel_vista_surface_post_pass"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: post_process.destination,
            depth_slice: None,
            resolve_target: None,
            ops: Operations::default(),
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    };

    let mut render_pass = ctx.command_encoder().begin_render_pass(&pass_descriptor);
    render_pass.set_pipeline(render_pipeline);
    render_pass.set_bind_group(0, &bind_group, &[]);
    render_pass.draw(0..3, 0..1);
}

// --- CPU reference matching surface_post.wesl -------------------------------

/// CPU buffers representing one frame of the SURFACE, ID and linear-distance
/// targets (row-major, `width × height`).
#[derive(Clone, Debug)]
pub struct SurfaceFrame {
    pub width: u32,
    pub height: u32,
    /// Pre-post sRGB pixels `[r, g, b]` for each pixel.
    pub rgb: Vec<[u8; 3]>,
    /// Per-pixel `R16Uint` surface/object ID (`0` = sky / no surface).
    pub id: Vec<u16>,
    /// Per-pixel linear distance in metres (ignored where `id == 0`).
    pub distance: Vec<f32>,
}

/// CPU reference of `surface_post.wesl`: runs the 64³ OKLab palette LUT and
/// 1 px ID + depth outlines on every `ID != 0` pixel, returning RGBA8 sRGB
/// pixels (`a = 0` for sky, `a = 255` for surface pixels).
pub fn apply_surface_post(
    frame: &SurfaceFrame,
    palette: &Palette,
    lut: &PaletteLut,
) -> Vec<[u8; 4]> {
    let (w, h) = (frame.width as i32, frame.height as i32);
    let named = |name: &str| {
        palette
            .swatches
            .iter()
            .position(|s| s.name == name)
            .expect("haze colour in palette") as u8
    };
    let haze_near = named("Near Mass");
    let haze_far = named("Mid Ridge");
    let sky_rgb = palette.swatches[0].rgb;

    let at = |x: i32, y: i32| -> usize {
        let cx = x.clamp(0, w - 1) as usize;
        let cy = y.clamp(0, h - 1) as usize;
        cy * frame.width as usize + cx
    };

    // The inverse distance a neighbour would have on the plane through
    // (x, y) and the pixel on its opposite side: inverse depth runs straight
    // across the screen on a plane. Sky or off-screen there: no slope.
    let expected_inverse = |dist_here: f32, ox: i32, oy: i32| -> f32 {
        let w_here = 1.0 / dist_here;
        if !(0..w).contains(&ox) || !(0..h).contains(&oy) {
            return w_here;
        }
        let o = at(ox, oy);
        if frame.id[o] == SURFACE_ID_SKY {
            return w_here;
        }
        2.0 * w_here - 1.0 / frame.distance[o]
    };

    let is_edge = |id_here: u16, dist_here: f32, x: i32, y: i32, dx: i32, dy: i32| -> bool {
        let idx = at(x + dx, y + dy);
        let n_id = frame.id[idx];
        if n_id == SURFACE_ID_SKY {
            return true;
        }
        let n_dist = frame.distance[idx];
        // Farther than the surface through here would put it, by more than
        // DEPTH_EDGE_THRESHOLD: flat ground at a grazing angle is no edge.
        let expected = expected_inverse(dist_here, x - dx, y - dy);
        if expected - 1.0 / n_dist > DEPTH_EDGE_THRESHOLD / dist_here {
            return true;
        }
        if n_id != id_here {
            let eps = dist_here * 0.001;
            if dist_here + eps < n_dist {
                return true;
            }
            if (dist_here - n_dist).abs() <= eps && id_here > n_id {
                return true;
            }
        }
        false
    };

    let mut out = Vec::with_capacity(frame.rgb.len());
    for y in 0..h {
        for x in 0..w {
            let idx = (y as usize) * (frame.width as usize) + (x as usize);
            let id = frame.id[idx];
            if id == SURFACE_ID_SKY {
                out.push([sky_rgb[0], sky_rgb[1], sky_rgb[2], 0]);
                continue;
            }
            let mut palette_idx = lut.index(frame.rgb[idx]);
            let dist = frame.distance[idx];
            if dist < OUTLINE_FADE_DISTANCE {
                let outlined = is_edge(id, dist, x, y, -1, 0)
                    || is_edge(id, dist, x, y, 1, 0)
                    || is_edge(id, dist, x, y, 0, -1)
                    || is_edge(id, dist, x, y, 0, 1);
                if outlined {
                    palette_idx = if dist < OUTLINE_HAZE_DISTANCE {
                        palette.shift(palette_idx, -2)
                    } else if dist < OUTLINE_HAZE_FAR_DISTANCE {
                        haze_near
                    } else {
                        haze_far
                    };
                }
            }
            let [r, g, b] = palette.swatches[usize::from(palette_idx)].rgb;
            out.push([r, g, b, 255]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use crate::render::view3d::surface::{
        shade_surface, SurfaceLighting, SURFACE_FLAG_GROUND_NOISE, SURFACE_ID_CLIFF,
        SURFACE_ID_GROUND, SURFACE_ID_OBJECT_BASE, SURFACE_ID_ROAD,
    };
    use crate::render::view3d::terrain::{mesh_chunk, Neighbourhood, TerrainColours};
    use std::path::Path;
    use std::process::Command;
    use std::sync::Arc;
    use varif_core::ChunkCoord;

    #[test]
    fn surface_post_shader_parses_as_valid_wesl() {
        use bevy::shader::{Shader, ShaderCache, ShaderCacheSource, ShaderImport};

        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => Ok(String::new()),
            });
        let mut fullscreen = Shader::from_wesl(
            "struct FullscreenVertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32>, }",
            "bevy_core_pipeline/fullscreen_vertex_shader.wesl",
        );
        fullscreen.import_path =
            ShaderImport::Custom("bevy_core_pipeline::fullscreen_vertex_shader".into());
        let fs_id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(20));
        cache.set_shader(fs_id, fullscreen);

        let shader = Shader::from_wesl(SURFACE_POST_SHADER_SOURCE, SURFACE_POST_SHADER_PATH);
        let id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(21));
        cache.set_shader(id, shader);

        let compiled = cache
            .get(0, id, &[])
            .expect("surface_post.wesl compiles through Bevy's WESL cache");
        assert!(compiled.contains("fn fragment"));
    }

    /// Outlines are 1 px on the inner side of the nearer surface:
    /// - 2 ramp steps darker under 200 m (never flat black when the ramp starts lighter),
    /// - haze steps between 200 m and 5 km,
    /// - none past 5 km,
    /// - sky (ID == 0) is left transparent and untouched.
    #[test]
    fn outlines_sit_one_pixel_inside_the_nearer_surface_and_follow_distance_tiers() {
        let palette = Palette::bundled();
        let lut = PaletteLut::bake(&palette, LightMode::Day);
        let grass_lit = palette.nearest([0xB9, 0xB0, 0x5E], &[]);
        let grass_rgb = palette.swatches[usize::from(grass_lit)].rgb;
        let expected_dark =
            palette.swatches[usize::from(palette.shift(lut.index(grass_rgb), -2))].rgb;
        let near_mass = palette
            .swatches
            .iter()
            .find(|s| s.name == "Near Mass")
            .unwrap()
            .rgb;
        let mid_ridge = palette
            .swatches
            .iter()
            .find(|s| s.name == "Mid Ridge")
            .unwrap()
            .rgb;

        // 7 x 3 strip: sky on col 0, nearer object on cols 1..=3, farther ground on cols 4..=6.
        let make_frame = |near_dist: f32, far_dist: f32| {
            let (w, h) = (7u32, 3u32);
            let mut rgb = vec![grass_rgb; (w * h) as usize];
            let mut id = vec![SURFACE_ID_GROUND; (w * h) as usize];
            let mut distance = vec![far_dist; (w * h) as usize];
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) as usize;
                    if x == 0 {
                        id[i] = SURFACE_ID_SKY;
                        rgb[i] = [12, 34, 56]; // off-palette sky must stay untouched (alpha 0)
                        distance[i] = 1e9;
                    } else if x <= 3 {
                        id[i] = SURFACE_ID_OBJECT_BASE;
                        distance[i] = near_dist;
                    }
                }
            }
            SurfaceFrame {
                width: w,
                height: h,
                rgb,
                id,
                distance,
            }
        };

        // Under 200 m: col 0 is sky (alpha 0), cols 1 and 3 are outlined (inner side of object),
        // col 2 is interior (not outlined), col 4 is behind object (not outlined).
        let near_out = apply_surface_post(&make_frame(10.0, 20.0), &palette, &lut);
        let row = |x: usize| near_out[7 + x];
        assert_eq!(row(0)[3], 0, "sky stays transparent");
        assert_eq!(
            [row(1)[0], row(1)[1], row(1)[2]],
            expected_dark,
            "sky silhouette"
        );
        assert_eq!(
            [row(2)[0], row(2)[1], row(2)[2]],
            palette.swatches[usize::from(lut.index(grass_rgb))].rgb,
            "interior un-outlined"
        );
        assert_eq!(
            [row(3)[0], row(3)[1], row(3)[2]],
            expected_dark,
            "nearer side outlined"
        );
        assert_eq!(
            [row(4)[0], row(4)[1], row(4)[2]],
            palette.swatches[usize::from(lut.index(grass_rgb))].rgb,
            "farther side not outlined"
        );
        assert_ne!(expected_dark, [0, 0, 0], "outline is never flat black");

        // Between 200 m and 1.5 km: Near Mass haze outline.
        let mid_out = apply_surface_post(&make_frame(500.0, 700.0), &palette, &lut);
        assert_eq!(
            [mid_out[7 + 3][0], mid_out[7 + 3][1], mid_out[7 + 3][2]],
            near_mass
        );

        // Between 1.5 km and 5 km: Mid Ridge haze outline.
        let far_out = apply_surface_post(&make_frame(2500.0, 3500.0), &palette, &lut);
        assert_eq!(
            [far_out[7 + 3][0], far_out[7 + 3][1], far_out[7 + 3][2]],
            mid_ridge
        );

        // Past 5 km: no outline.
        let beyond_out = apply_surface_post(&make_frame(6000.0, 8000.0), &palette, &lut);
        assert_eq!(
            [
                beyond_out[7 + 3][0],
                beyond_out[7 + 3][1],
                beyond_out[7 + 3][2]
            ],
            palette.swatches[usize::from(lut.index(grass_rgb))].rgb
        );
    }

    /// Depth edges (> 3% jump) outline even when both pixels share the same ID;
    /// coplanar ID borders draw 1 px on the higher-ID side only.
    #[test]
    fn depth_edges_and_coplanar_id_borders_are_one_pixel_wide() {
        let palette = Palette::bundled();
        let lut = PaletteLut::bake(&palette, LightMode::Day);
        let grass_lit = palette.nearest([0xB9, 0xB0, 0x5E], &[]);
        let grass_rgb = palette.swatches[usize::from(grass_lit)].rgb;
        let base_rgb = palette.swatches[usize::from(lut.index(grass_rgb))].rgb;
        let outline_rgb =
            palette.swatches[usize::from(palette.shift(lut.index(grass_rgb), -2))].rgb;

        // Same ID everywhere, depth jumps from 10 m to 11 m (> 3%) between col 2 and col 3.
        let frame = SurfaceFrame {
            width: 6,
            height: 1,
            rgb: vec![grass_rgb; 6],
            id: vec![SURFACE_ID_GROUND; 6],
            distance: vec![10.0, 10.0, 10.0, 11.0, 11.0, 11.0],
        };
        let out = apply_surface_post(&frame, &palette, &lut);
        assert_eq!([out[1][0], out[1][1], out[1][2]], base_rgb);
        assert_eq!(
            [out[2][0], out[2][1], out[2][2]],
            outline_rgb,
            "nearer pixel gets depth outline"
        );
        assert_eq!(
            [out[3][0], out[3][1], out[3][2]],
            base_rgb,
            "farther pixel does not"
        );

        // Coplanar road (ID 3) meeting ground (ID 1) at identical distance: 1 px on road side only.
        let coplanar = SurfaceFrame {
            width: 6,
            height: 1,
            rgb: vec![grass_rgb; 6],
            id: vec![
                SURFACE_ID_GROUND,
                SURFACE_ID_GROUND,
                SURFACE_ID_GROUND,
                SURFACE_ID_ROAD,
                SURFACE_ID_ROAD,
                SURFACE_ID_ROAD,
            ],
            distance: vec![10.0; 6],
        };
        let out = apply_surface_post(&coplanar, &palette, &lut);
        assert_eq!(
            [out[2][0], out[2][1], out[2][2]],
            base_rgb,
            "lower-ID side not outlined"
        );
        assert_eq!(
            [out[3][0], out[3][1], out[3][2]],
            outline_rgb,
            "higher-ID side outlined 1 px"
        );
        assert_eq!(
            [out[4][0], out[4][1], out[4][2]],
            base_rgb,
            "interior road not outlined"
        );
    }

    /// Flat ground seen at a grazing angle is not outlined, however fast its
    /// depth grows from row to row: past about 20 m from a standing eye each
    /// row is more than 3% farther than the last, and the old test darkened
    /// the whole road ahead (3 Jhuze, 04:58, on the road to Yhlgrym). A real
    /// drop behind it still is.
    #[test]
    fn flat_ground_at_a_grazing_angle_is_not_an_edge() {
        let palette = Palette::bundled();
        let lut = PaletteLut::bake(&palette, LightMode::Day);
        let road = palette.nearest([0xB9, 0xB0, 0x5E], &[]);
        let road_rgb = palette.swatches[usize::from(road)].rgb;
        let base_rgb = palette.swatches[usize::from(lut.index(road_rgb))].rgb;
        let outline_rgb = palette.swatches[usize::from(palette.shift(lut.index(road_rgb), -2))].rgb;

        // A column of rows up the screen over flat ground: inverse distance
        // falls by the same amount each row (from 15 m to 150 m, each row
        // 10% to 60% farther than the one below), then a drop to 400 m.
        let mut distance: Vec<f32> = (0..9)
            .map(|k| 1.0 / (1.0 / 15.0 - k as f32 * 0.0067))
            .collect();
        assert!(distance.windows(2).all(|p| p[1] > p[0] * 1.1));
        distance.push(400.0);
        let height = distance.len() as u32;
        let frame = SurfaceFrame {
            width: 1,
            height,
            rgb: vec![road_rgb; distance.len()],
            id: vec![SURFACE_ID_ROAD; distance.len()],
            distance,
        };
        let out = apply_surface_post(&frame, &palette, &lut);
        let rgb = |i: usize| [out[i][0], out[i][1], out[i][2]];
        // Row 0 is on the canvas edge, with nothing beyond it to give the
        // slope (the canvas's guard band hides it).
        for row in 1..8 {
            assert_eq!(rgb(row), base_rgb, "row {row} of flat ground outlined");
        }
        assert_eq!(rgb(8), outline_rgb, "the edge before the drop is outlined");
    }

    /// Done when (Pixel Vista roadmap step 46): a SURFACE capture is 100% in
    /// palette under `palette_check.py --strict-mode`, across every LightMode.
    /// Renders real slice terrain (including roads, cliffs, biome ground, sky
    /// and deliberate off-palette blend noise before the LUT) through the Step
    /// 46 surface shading + LUT + outline pass, writes a PNG for each mode, and
    /// checks it with `varif-art/tools/palette_check.py check --strict-mode`.
    #[test]
    fn surface_capture_is_100_percent_in_palette_under_palette_check_strict_mode() {
        let gen = slice_ground();
        let palette = Palette::bundled();
        let colours = TerrainColours::new(&palette, &gen.maps.table);
        let start = gen.roads.lines[0].start().chunk();
        let n = Neighbourhood::gather(start, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
        let mesh = mesh_chunk(&n, &palette, &colours);
        assert!(!mesh.colours.is_empty());

        let (w, h) = (160u32, 90u32);
        let lighting = SurfaceLighting::default();

        // Build a representative SURFACE capture frame: top rows sky (ID = 0),
        // then slices of real shaded terrain triangles (ground, road, cliff)
        // at near, mid-haze and far-haze distances, plus deliberate off-palette
        // RGB values that the LUT must snap into palette.
        let mut rgb = Vec::with_capacity((w * h) as usize);
        let mut id = Vec::with_capacity((w * h) as usize);
        let mut distance = Vec::with_capacity((w * h) as usize);
        let tri_count = mesh.indices.len() / 3;

        for y in 0..h {
            for x in 0..w {
                if y < 12 {
                    // Sky band (ID = 0) with off-palette clear colour.
                    rgb.push([17, 29, 43]);
                    id.push(SURFACE_ID_SKY);
                    distance.push(1e9);
                    continue;
                }
                let tri = ((y as usize * w as usize + x as usize) * 7) % tri_count;
                let v0 = mesh.indices[tri * 3] as usize;
                let base = mesh.colours[v0];
                let normal = Vec3::from_array(mesh.normals[v0]);
                let pos = Vec3::from_array(mesh.positions[v0]);
                let surf_id = mesh.surface_ids[v0];
                let flags = mesh.flags[v0];

                let shaded = shade_surface(
                    &palette,
                    base,
                    normal,
                    pos,
                    ChunkCoord::new(start.x, start.y),
                    flags | SURFACE_FLAG_GROUND_NOISE,
                    &lighting,
                );
                let mut col = palette.swatches[usize::from(shaded)].rgb;
                // Deliberately perturb every 5th pixel off-palette to prove the
                // LUT catches off-palette blends before capture.
                if (x + y) % 5 == 0 {
                    col = [
                        col[0].saturating_add(7),
                        col[1].saturating_sub(5),
                        col[2].saturating_add(3),
                    ];
                }
                let dist = if y < 25 {
                    2500.0
                } else if y < 40 {
                    450.0
                } else {
                    18.0 + (y as f32 - 40.0) * 0.5
                };
                // Force some cliff/road/ground contrast columns so ID and depth
                // outlines fire across the capture.
                let pixel_id = if x == 50 {
                    SURFACE_ID_CLIFF
                } else if x == 100 {
                    SURFACE_ID_ROAD
                } else {
                    surf_id.max(SURFACE_ID_GROUND)
                };
                rgb.push(col);
                id.push(pixel_id);
                distance.push(dist);
            }
        }

        let frame = SurfaceFrame {
            width: w,
            height: h,
            rgb,
            id,
            distance,
        };

        let checker =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../varif-art/tools/palette_check.py");
        let tmp_dir = std::env::temp_dir().join("varif_step46_surface_check");
        std::fs::create_dir_all(&tmp_dir).unwrap();

        for (mode, token) in [
            (LightMode::Day, "day"),
            (LightMode::Golden, "golden"),
            (LightMode::Overcast, "overcast"),
            (LightMode::Night, "night"),
        ] {
            let lut = PaletteLut::bake(&palette, mode);
            let pixels = apply_surface_post(&frame, &palette, &lut);
            let allowed = mode.swatch_modes();

            // 1. In-process Rust check: 100% of opaque pixels are exact swatches
            //    of `mode`'s allowed swatch modes.
            let mut opaque_count = 0usize;
            for &[r, g, b, a] in &pixels {
                if a == 0 {
                    continue;
                }
                opaque_count += 1;
                let found = palette
                    .swatches
                    .iter()
                    .find(|s| s.rgb == [r, g, b])
                    .unwrap_or_else(|| panic!("off-palette pixel [{r}, {g}, {b}] in {token}"));
                assert!(
                    allowed.contains(&found.mode),
                    "swatch {} ({:?}) disallowed in {token}",
                    found.name,
                    found.mode
                );
            }
            assert!(opaque_count > 0);

            // 2. External check with `palette_check.py check --strict-mode`
            //    on a real PNG written with the mode token in its filename.
            let png_path = tmp_dir.join(format!("prop_surface_capture_{token}.png"));
            let raw: Vec<u8> = pixels.iter().flat_map(|p| *p).collect();
            let img = bevy::image::Image::new(
                bevy::render::render_resource::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                bevy::render::render_resource::TextureDimension::D2,
                raw,
                TextureFormat::Rgba8UnormSrgb,
                bevy::asset::RenderAssetUsages::MAIN_WORLD,
            );
            img.try_into_dynamic()
                .expect("RGBA8 converts to DynamicImage")
                .save(&png_path)
                .expect("writes SURFACE capture PNG");

            if checker.is_file() {
                let output = Command::new("python3")
                    .arg(&checker)
                    .args(["check", "--strict-mode"])
                    .arg(&png_path)
                    .output()
                    .expect("runs palette_check.py");
                assert!(
                    output.status.success(),
                    "palette_check.py --strict-mode failed for {token}:\n{}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            let _ = std::fs::remove_file(&png_path);
        }
        let _ = std::fs::remove_dir(&tmp_dir);
    }
}
