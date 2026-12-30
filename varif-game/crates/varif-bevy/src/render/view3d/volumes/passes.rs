//! The render world's side: the maps, the cover and the noise on the graphics
//! card, and the pass that marches through them into the VEIL target.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::core_pipeline::FullscreenShader;
use bevy::prelude::*;
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_2d_array, texture_3d, uniform_buffer,
};
use bevy::render::render_resource::{
    AddressMode, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, Extent3d, FilterMode, FragmentState,
    LoadOp, MipmapFilterMode, Operations, Origin3d, PipelineCache, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderStages, StoreOp, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect,
    TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
    TextureView, TextureViewDescriptor, TextureViewDimension, UniformBuffer,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::ExtractedView;
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use std::path::{Path, PathBuf};

use super::super::effects::EffectsStep;
use super::super::id_pass::PixelVistaSurfacePass;
use super::super::params::PassInputs;
use super::super::post::SurfacePostSet;
use super::super::targets::VEIL_FORMAT;
use super::air::SIDE;
use super::noise::{NOISE_BYTES, NOISE_SIDE, NOISE_SIZES};
use super::{
    AirFrame, AirUniform, Sheet, COVER_SIDE, MAP_LAYERS, VOLUMES_SHADER_PATH, VOLUMES_SHADER_SOURCE,
};

/// Registers the shader and the pass (no pass in headless tests without
/// `RenderApp`).
pub(super) fn build_passes(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(VOLUMES_SHADER_PATH),
            VOLUMES_SHADER_SOURCE.as_bytes(),
        );
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .add_systems(RenderStartup, init_pipeline)
        .add_systems(
            Render,
            send_the_sheets.in_set(RenderSystems::PrepareResources),
        )
        .add_systems(
            Core3d,
            volumes_pass
                .in_set(Core3dSystems::PostProcess)
                .after(SurfacePostSet)
                .before(EffectsStep::Volumes),
        );
}

/// A texture filled from a [`Sheet`], and which filling of it it has.
struct Filled {
    texture: Texture,
    view: TextureView,
    size: Extent3d,
    /// Bytes in a texel, and how many sizes there are of it.
    texel: u32,
    sizes: u32,
    has: u32,
}

impl Filled {
    fn new(
        device: &RenderDevice,
        label: &str,
        size: Extent3d,
        (dimension, shown_as): (TextureDimension, TextureViewDimension),
        (format, texel): (TextureFormat, u32),
        sizes: u32,
    ) -> Filled {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: sizes,
            sample_count: 1,
            dimension,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor {
            dimension: Some(shown_as),
            ..default()
        });
        Filled {
            texture,
            view,
            size,
            texel,
            sizes,
            has: 0,
        }
    }

    /// Sends `sheet` to the card if it has changed since.
    fn fill(&mut self, queue: &RenderQueue, sheet: &Sheet) {
        if sheet.filling == self.has {
            return;
        }
        self.has = sheet.filling;
        let mut from = 0;
        let is_solid = self.texture.dimension() == TextureDimension::D3;
        for mip_level in 0..self.sizes {
            let size = Extent3d {
                width: self.size.width >> mip_level,
                height: self.size.height >> mip_level,
                depth_or_array_layers: if is_solid {
                    self.size.depth_or_array_layers >> mip_level
                } else {
                    self.size.depth_or_array_layers
                },
            };
            let row = size.width * self.texel;
            let bytes = (row * size.height * size.depth_or_array_layers) as usize;
            queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level,
                    origin: Origin3d::ZERO,
                    aspect: TextureAspect::All,
                },
                &sheet.bytes[from..from + bytes],
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(size.height),
                },
                size,
            );
            from += bytes;
        }
    }
}

#[derive(Resource)]
struct AirPipeline {
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedRenderPipelineId,
    maps: Filled,
    cover: Filled,
    noise: Filled,
    held: Sampler,
    tiled: Sampler,
}

fn init_pipeline(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fullscreen: Res<FullscreenShader>,
    device: Res<RenderDevice>,
    pipeline_cache: Res<PipelineCache>,
) {
    let shader: Handle<Shader> = asset_server.load(format!("embedded://{VOLUMES_SHADER_PATH}"));
    let smooth = TextureSampleType::Float { filterable: true };
    let layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_volumes_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer::<AirUniform>(false),
                texture_2d(TextureSampleType::Depth),
                texture_2d_array(smooth),
                texture_2d(smooth),
                texture_3d(smooth),
                sampler(SamplerBindingType::Filtering),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    let pipeline = pipeline_cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("pixel_vista_volumes_pipeline".into()),
        layout: vec![layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            shader,
            entry_point: Some("volumes_fragment".into()),
            targets: vec![Some(ColorTargetState {
                format: VEIL_FORMAT,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    let square = |side: u32, depth_or_array_layers: u32| Extent3d {
        width: side,
        height: side,
        depth_or_array_layers,
    };
    let sampler = |label, mode| {
        device.create_sampler(&SamplerDescriptor {
            label: Some(label),
            address_mode_u: mode,
            address_mode_v: mode,
            address_mode_w: mode,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..default()
        })
    };
    commands.insert_resource(AirPipeline {
        layout,
        pipeline,
        maps: Filled::new(
            &device,
            "air_maps",
            square(SIDE as u32, MAP_LAYERS as u32),
            (TextureDimension::D2, TextureViewDimension::D2Array),
            (TextureFormat::Rgba16Float, 8),
            1,
        ),
        cover: Filled::new(
            &device,
            "air_cover",
            square(COVER_SIDE as u32, 1),
            (TextureDimension::D2, TextureViewDimension::D2),
            (TextureFormat::R16Float, 2),
            1,
        ),
        noise: Filled::new(
            &device,
            "air_noise",
            square(NOISE_SIDE, NOISE_SIDE),
            (TextureDimension::D3, TextureViewDimension::D3),
            (TextureFormat::Rg8Unorm, NOISE_BYTES as u32),
            NOISE_SIZES,
        ),
        held: sampler("air_held", AddressMode::ClampToEdge),
        tiled: sampler("air_tiled", AddressMode::Repeat),
    });
}

/// Sends what has changed to the graphics card.
fn send_the_sheets(
    frame: Option<Res<AirFrame>>,
    pipeline: Option<ResMut<AirPipeline>>,
    queue: Res<RenderQueue>,
) {
    let (Some(frame), Some(mut air)) = (frame, pipeline) else {
        return;
    };
    let air = &mut *air;
    for (texture, sheet) in [
        (&mut air.maps, &frame.maps),
        (&mut air.cover, &frame.cover),
        (&mut air.noise, &frame.noise),
    ] {
        texture.fill(&queue, sheet);
    }
}

/// Marches through the air into the VEIL target, or clears it when there is
/// nothing in the air.
fn volumes_pass(
    view: ViewQuery<(&ExtractedView, &ViewPrepassTextures), With<PixelVistaSurfacePass>>,
    pass: PassInputs,
    frame: Option<Res<AirFrame>>,
    air: Option<Res<AirPipeline>>,
    mut ctx: RenderContext,
) {
    let (view, prepass) = view.into_inner();
    let Some(veil) = (pass.targets.as_ref()).and_then(|targets| pass.gpu_images.get(&targets.veil))
    else {
        return;
    };
    let drawn = frame
        .as_ref()
        .and_then(|frame| frame.look)
        .zip(air.as_ref())
        .zip(prepass.depth_only_view())
        .and_then(|((look, air), depth)| {
            let pipeline = pass.pipeline_cache.get_render_pipeline(air.pipeline)?;
            let is_full = [&air.maps, &air.cover, &air.noise]
                .iter()
                .all(|sheet| sheet.has > 0);
            is_full.then_some((look, air, depth, pipeline))
        })
        .and_then(|(look, air, depth, pipeline)| {
            let mut uniform = UniformBuffer::from(AirUniform {
                view_from_clip: view.clip_from_view.inverse(),
                world_from_view: view.world_from_view.to_matrix(),
                ..look
            });
            uniform.write_buffer(ctx.render_device(), &pass.render_queue);
            let group = ctx.render_device().create_bind_group(
                "pixel_vista_volumes_bind_group",
                &pass.pipeline_cache.get_bind_group_layout(&air.layout),
                &BindGroupEntries::sequential((
                    uniform.binding()?,
                    depth,
                    &air.maps.view,
                    &air.cover.view,
                    &air.noise.view,
                    &air.held,
                    &air.tiled,
                )),
            );
            Some((pipeline, group))
        });
    let mut render_pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("pixel_vista_volumes_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &veil.texture_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Default::default()),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    if let Some((pipeline, group)) = &drawn {
        render_pass.set_pipeline(pipeline);
        render_pass.set_bind_group(0, group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}
