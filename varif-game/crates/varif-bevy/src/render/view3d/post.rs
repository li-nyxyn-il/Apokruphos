//! Outlines on the lit surfaces (Lighting System Spec B1, Pixel Vista spec
//! §3.4).
//!
//! Runs on the HDR frame in `Core3dSystems::PostProcess`, before the effects,
//! the bloom and the tone curve:
//! - Pixels with `ID == 0` (sky, no surface) are written as transparent
//!   `"Void Ink"`, so the effects composite can place the sky behind them.
//! - Characters and props (IDs from `SURFACE_ID_OBJECT_BASE` up) get a 1 px
//!   outline, a darker version of the lit pixel, on the inner side of the
//!   nearer surface, at ID edges and at depth edges (> 3% of distance,
//!   PLACEHOLDER). A depth edge is measured from the plane through the pixel
//!   and its opposite neighbour, so a flat side at a grazing angle, whose
//!   depth grows fast from pixel to pixel, is not outlined.
//! - Terrain is never outlined.
//!
//! [`apply_outlines`] is the same pass on CPU buffers, for headless tests.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::core_pipeline::FullscreenShader;
use bevy::post_process::bloom::bloom;
use bevy::prelude::*;
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId,
    Canonical, ColorTargetState, ColorWrites, FragmentState, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    ShaderStages, ShaderType, Specializer, SpecializerKey, TextureFormat, TextureSampleType,
    UniformBuffer, Variants,
};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use std::path::{Path, PathBuf};

use super::effects::srgb_to_linear;
use super::id_pass::PixelVistaSurfacePass;
use super::lighting::LightingDebug;
use super::params::PassInputs;
use super::surface::{SURFACE_ID_OBJECT_BASE, SURFACE_ID_SKY};
use crate::render::palette::Palette;

/// Embedded path for the surface post-process shader.
pub const SURFACE_POST_SHADER_PATH: &str = "varif_bevy/view3d/surface_post.wesl";

/// The surface post-process shader source.
pub const SURFACE_POST_SHADER_SOURCE: &str = include_str!("surface_post.wesl");

/// Depth jump, as a share of distance beyond where the surface through the
/// pixel would put its neighbour, that triggers a depth outline (spec §3.4:
/// 3%, PLACEHOLDER).
pub const DEPTH_EDGE_THRESHOLD: f32 = 0.03;

/// How much of the lit pixel an outline keeps. PLACEHOLDER.
pub const OUTLINE_KEEP: f32 = 0.35;

/// Outlines are full to this distance in metres, then fade. PLACEHOLDER.
pub const OUTLINE_FULL_DISTANCE: f32 = 200.0;

/// Outlines are gone past this distance in metres. PLACEHOLDER.
pub const OUTLINE_GONE_DISTANCE: f32 = 1500.0;

/// Registers the outline pass in the render app (no-op in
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
                .before(bloom),
        );
}

/// The outline pass, for passes that run after it (the
/// effects composite, step 48).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SurfacePostSet;

#[derive(Clone, Copy, ShaderType)]
struct SurfacePostUniform {
    view_from_clip: Mat4,
    depth_threshold: f32,
    fade: Vec2,
    outline_keep: f32,
    outlines: u32,
    void_ink: Vec4,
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
    pass: PassInputs,
    debug: Option<Res<LightingDebug>>,
    pipeline: Res<SurfacePostPipeline>,
    mut void_ink: Local<Option<Vec3>>,
    mut ctx: RenderContext,
) {
    let PassInputs {
        targets,
        gpu_images,
        pipeline_cache,
        render_queue,
        ..
    } = pass;
    let (extracted_view, view_target, prepass_textures, pipeline_id) = view.into_inner();

    let Some(targets) = targets else {
        return;
    };
    let Some(render_pipeline) = pipeline_cache.get_render_pipeline(pipeline_id.0) else {
        return;
    };
    let Some(depth_view) = prepass_textures.depth_only_view() else {
        return;
    };
    let Some(id_img) = gpu_images.get(&targets.id) else {
        return;
    };

    let void_ink = *void_ink.get_or_insert_with(|| linear_rgb(Palette::bundled().swatches[0].rgb));
    let is_ortho = (extracted_view.clip_from_view.w_axis.w - 1.0).abs() < 1e-4;
    let (depth_threshold, fade) = if is_ortho {
        (1.0, Vec2::new(1e8, 1e9))
    } else {
        (
            DEPTH_EDGE_THRESHOLD,
            Vec2::new(OUTLINE_FULL_DISTANCE, OUTLINE_GONE_DISTANCE),
        )
    };
    let albedo = debug.is_some_and(|d| *d == LightingDebug::Albedo);
    let mut uniform = UniformBuffer::from(SurfacePostUniform {
        view_from_clip: extracted_view.clip_from_view.inverse(),
        depth_threshold,
        fade,
        outline_keep: OUTLINE_KEEP,
        outlines: u32::from(!albedo),
        void_ink: void_ink.extend(1.0),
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

/// An sRGB colour in linear light.
fn linear_rgb(rgb: [u8; 3]) -> Vec3 {
    Vec3::from_array(rgb.map(srgb_to_linear))
}

/// CPU buffers representing one frame of the SURFACE, ID and linear-distance
/// targets (row-major, `width × height`).
#[derive(Clone, Debug)]
pub struct SurfaceFrame {
    pub width: u32,
    pub height: u32,
    /// The lit frame, linear and HDR.
    pub lit: Vec<Vec3>,
    /// Per-pixel `R16Uint` surface/object ID (`0` = sky / no surface).
    pub id: Vec<u16>,
    /// Per-pixel linear distance in metres (ignored where `id == 0`).
    pub distance: Vec<f32>,
}

/// CPU reference of `surface_post.wesl` in the 3D view: each pixel's linear
/// colour, with 0 in w for sky and 1 for a surface. `albedo` is
/// [`LightingDebug::Albedo`], which draws no outlines.
pub fn apply_outlines(frame: &SurfaceFrame, palette: &Palette, albedo: bool) -> Vec<Vec4> {
    let (w, h) = (frame.width as i32, frame.height as i32);
    let void_ink = linear_rgb(palette.swatches[0].rgb);

    let at = |x: i32, y: i32| -> usize {
        let cx = x.clamp(0, w - 1) as usize;
        let cy = y.clamp(0, h - 1) as usize;
        cy * frame.width as usize + cx
    };

    // The inverse distance a neighbour would have on the plane through
    // (x, y) and the pixel on its opposite side: inverse depth runs straight
    // across the screen on a plane. Sky, off-screen or another surface
    // there: no slope.
    let expected_inverse = |id_here: u16, dist_here: f32, ox: i32, oy: i32| -> f32 {
        let w_here = 1.0 / dist_here;
        if !(0..w).contains(&ox) || !(0..h).contains(&oy) {
            return w_here;
        }
        let o = at(ox, oy);
        if frame.id[o] == SURFACE_ID_SKY || frame.id[o] != id_here {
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
        let expected = expected_inverse(id_here, dist_here, x - dx, y - dy);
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

    let mut out = Vec::with_capacity(frame.lit.len());
    for y in 0..h {
        for x in 0..w {
            let idx = at(x, y);
            let id = frame.id[idx];
            if id == SURFACE_ID_SKY {
                out.push(void_ink.extend(0.0));
                continue;
            }
            let lit = frame.lit[idx];
            let dist = frame.distance[idx];
            let outlined = id >= SURFACE_ID_OBJECT_BASE
                && !albedo
                && (is_edge(id, dist, x, y, -1, 0)
                    || is_edge(id, dist, x, y, 1, 0)
                    || is_edge(id, dist, x, y, 0, -1)
                    || is_edge(id, dist, x, y, 0, 1));
            let keep = if outlined {
                let gone = (dist - OUTLINE_FULL_DISTANCE)
                    / (OUTLINE_GONE_DISTANCE - OUTLINE_FULL_DISTANCE);
                OUTLINE_KEEP + (1.0 - OUTLINE_KEEP) * gone.clamp(0.0, 1.0)
            } else {
                1.0
            };
            out.push((lit * keep).extend(1.0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::effects::linear_to_srgb;
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use crate::render::view3d::road_band::RoadBand;
    use crate::render::view3d::surface::{
        surface_albedo, SURFACE_FLAG_GROUND_NOISE, SURFACE_ID_CLIFF, SURFACE_ID_GROUND,
        SURFACE_ID_ROAD, TERRAIN_TEXELS_PER_METRE,
    };
    use crate::render::view3d::terrain::{mesh_chunk, Neighbourhood, Setting, TerrainColours};
    use std::process::Command;
    use std::sync::Arc;

    #[test]
    fn surface_post_shader_validates() {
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

        let wgsl = cache
            .get(0, id, &[])
            .expect("surface_post.wesl compiles through Bevy's WESL cache");
        super::super::tests::validate_wgsl(&wgsl);
        let line = format!("const OBJECT_BASE: u32 = {SURFACE_ID_OBJECT_BASE}u;");
        assert!(SURFACE_POST_SHADER_SOURCE.contains(&line));
    }

    /// A strip one row high, all one lit colour, brighter than white in red.
    const LIT: Vec3 = Vec3::new(1.6, 0.5, 0.25);

    fn strip(id: &[u16], distance: &[f32]) -> SurfaceFrame {
        SurfaceFrame {
            width: id.len() as u32,
            height: 1,
            lit: vec![LIT; id.len()],
            id: id.to_vec(),
            distance: distance.to_vec(),
        }
    }

    /// How much of [`LIT`] each surface pixel keeps, checking that its hue is
    /// kept; `None` for sky.
    fn kept(frame: &SurfaceFrame) -> Vec<Option<f32>> {
        apply_outlines(frame, &Palette::bundled(), false)
            .into_iter()
            .map(|p| {
                (p.w > 0.0).then(|| {
                    let keep = p.x / LIT.x;
                    assert!((p.truncate() - LIT * keep).length() < 1e-5, "{p}");
                    keep
                })
            })
            .collect()
    }

    const PROP: u16 = SURFACE_ID_OBJECT_BASE;
    const EDGE: Option<f32> = Some(OUTLINE_KEEP);
    const CLEAR: Option<f32> = Some(1.0);

    /// A prop's outline is 1 px, a darker version of the lit pixel, on the
    /// prop's own side, against the sky and against what is behind it. It
    /// fades with distance.
    #[test]
    fn outlines_sit_one_pixel_inside_a_prop_and_fade_far_off() {
        let g = SURFACE_ID_GROUND;
        let id = [0, PROP, PROP, PROP, g, g];
        let at = |near: f32| strip(&id, &[1e9, near, near, near, near * 2.0, near * 2.0]);
        assert_eq!(kept(&at(10.0)), [None, EDGE, CLEAR, EDGE, CLEAR, CLEAR]);
        let far = kept(&at(800.0))[1].unwrap();
        assert!(far > OUTLINE_KEEP && far < 1.0, "{far}");
        assert_eq!(kept(&at(2000.0))[1], CLEAR);
    }

    /// Terrain gets no outline: not against the sky, not at a drop, and not
    /// where a road or a cliff meets the ground.
    #[test]
    fn terrain_gets_no_outline() {
        let (g, r, c) = (SURFACE_ID_GROUND, SURFACE_ID_ROAD, SURFACE_ID_CLIFF);
        let frame = strip(
            &[0, g, g, g, r, r, c, 0],
            &[1e9, 10.0, 10.0, 40.0, 40.0, 40.0, 55.0, 1e9],
        );
        for keep in kept(&frame).into_iter().flatten() {
            assert_eq!(keep, 1.0);
        }
    }

    /// Two props side by side: a drop between two parts of one is outlined
    /// on the near part, and level ones only on the higher ID's side.
    #[test]
    fn depth_edges_and_level_borders_are_one_pixel_wide() {
        let one = strip(&[PROP; 6], &[10.0, 10.0, 10.0, 11.0, 11.0, 11.0]);
        assert_eq!(kept(&one), [CLEAR, CLEAR, EDGE, CLEAR, CLEAR, CLEAR]);
        let next = PROP + 1;
        let two = strip(&[PROP, PROP, PROP, next, next, next], &[10.0; 6]);
        assert_eq!(kept(&two), [CLEAR, CLEAR, CLEAR, EDGE, CLEAR, CLEAR]);
    }

    /// A flat side seen at a grazing angle is not outlined, however fast its
    /// depth grows from pixel to pixel; a real drop at its end is.
    #[test]
    fn a_flat_side_at_a_grazing_angle_is_not_an_edge() {
        // Inverse distance falls by the same amount each pixel, from 15 m to
        // 77 m, then drops to 400 m.
        let mut distance: Vec<f32> = (0..9)
            .map(|k| 1.0 / (1.0 / 15.0 - k as f32 * 0.0067))
            .collect();
        assert!(distance.windows(2).all(|p| p[1] > p[0] * 1.1));
        distance.push(400.0);
        let kept = kept(&strip(&[PROP; 10], &distance));
        // Pixel 0 is on the canvas edge, with nothing beyond it to give the
        // slope (the canvas's guard band hides it).
        assert!(kept[1..8].iter().all(|k| *k == CLEAR), "{kept:?}");
        assert_eq!(kept[8], EDGE);
    }

    /// Every pixel of the albedo view is a palette colour: real slice
    /// terrain, a prop with no outline and the empty sky, checked here and
    /// with `varif-art/tools/palette_check.py check --strict-mode`.
    #[test]
    fn every_pixel_of_the_albedo_view_is_a_palette_colour() {
        let gen = slice_ground();
        let palette = Palette::bundled();
        let colours = TerrainColours::new(&palette, &gen.maps.table);
        let start = gen.roads.lines[0].start().chunk();
        let n = Neighbourhood::gather(start, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
        let mesh = mesh_chunk(
            &n,
            &colours,
            &RoadBand::near(&gen.roads, start),
            &Setting::of(&n, gen.seed, &gen.maps),
        );
        let triangles = mesh.indices.len() / 3;
        assert!(triangles > 0);

        let (w, h) = (160u32, 90u32);
        let mut frame = SurfaceFrame {
            width: w,
            height: h,
            lit: Vec::new(),
            id: Vec::new(),
            distance: Vec::new(),
        };
        for y in 0..h {
            for x in 0..w {
                let v = mesh.indices[((y * w + x) as usize * 7 % triangles) * 3] as usize;
                let albedo = surface_albedo(
                    &palette,
                    mesh.colours[v],
                    Vec3::from_array(mesh.positions[v]),
                    start,
                    mesh.flags[v] | SURFACE_FLAG_GROUND_NOISE,
                    TERRAIN_TEXELS_PER_METRE,
                );
                let (id, distance) = if y < 12 {
                    (SURFACE_ID_SKY, 1e9)
                } else if (40..60).contains(&x) {
                    (PROP, 10.0)
                } else {
                    (mesh.surface_ids[v], 18.0)
                };
                frame
                    .lit
                    .push(linear_rgb(palette.swatches[usize::from(albedo)].rgb));
                frame.id.push(id);
                frame.distance.push(distance);
            }
        }
        let pixels: Vec<[u8; 3]> = apply_outlines(&frame, &palette, true)
            .into_iter()
            .map(|p| p.truncate().to_array().map(linear_to_srgb))
            .collect();
        for rgb in &pixels {
            assert!(
                palette.swatches.iter().any(|s| s.rgb == *rgb),
                "off-palette pixel {rgb:?}"
            );
        }

        let checker =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../varif-art/tools/palette_check.py");
        if !checker.is_file() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("varif_albedo_check_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("prop_albedo_view_day.png");
        let raw = pixels
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect();
        bevy::image::Image::new(
            bevy::render::render_resource::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            raw,
            TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::MAIN_WORLD,
        )
        .try_into_dynamic()
        .expect("RGBA8 converts to DynamicImage")
        .save(&png)
        .expect("writes the PNG");
        let output = Command::new("python3")
            .arg(&checker)
            .args(["check", "--strict-mode"])
            .arg(&png)
            .output()
            .expect("runs palette_check.py");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            output.status.success(),
            "palette_check.py --strict-mode failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
