//! The 3D surface ID pass (Pixel Vista roadmap step 46, spec §1.2 and §3.4).
//!
//! Renders every visible surface mesh into [`PixelVistaTargets::id`] (`R16Uint`,
//! cleared to `0` for sky / no surface) right after `Core3dSystems::MainPass`
//! and before `Core3dSystems::PostProcess`, depth-testing (`GreaterEqual`,
//! depth writes off) against the reverse-Z `ViewDepthStencilTexture` that the
//! main pass already filled.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::camera::visibility::ViewVisibility;
use bevy::core_pipeline::core_3d::CORE_3D_DEPTH_FORMAT;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::ecs::system::SystemParam;
use bevy::mesh::{MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::extract_component::ExtractComponent;
use bevy::render::mesh::allocator::MeshAllocator;
use bevy::render::mesh::{RenderMesh, RenderMeshBufferInfo};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::uniform_buffer;
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, CompareFunction, DepthBiasState, DepthStencilState,
    DynamicUniformBuffer, FragmentState, LoadOp, MultisampleState, Operations, PipelineCache,
    PolygonMode, PrimitiveState, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, ShaderStages, ShaderType, SpecializedMeshPipeline,
    SpecializedMeshPipelineError, SpecializedMeshPipelines, StencilState, StoreOp, VertexState,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewDepthStencilTexture};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::{Shader, ShaderDefVal};
use std::path::{Path, PathBuf};

use super::meadow::{GrassMaterial, GrassWind, ATTRIBUTE_BLADE};
use super::surface::{SurfaceMaterial, SurfaceObjectId, WaterSeen};
use super::targets::{PixelVistaTargets, ID_FORMAT};

/// Embedded path for the surface ID shader.
pub const SURFACE_ID_SHADER_PATH: &str = "varif_bevy/view3d/surface_id.wesl";

/// The surface ID shader source, with what bends the grass after it.
pub const SURFACE_ID_SHADER_SOURCE: &str = concat!(
    include_str!("surface_id.wesl"),
    include_str!("dither.wesl"),
    include_str!("sway.wesl")
);

/// How far the ID pass pulls its depth toward the camera, in units of the
/// depth buffer's last place, and per unit of depth slope. Reverse-Z, so
/// toward the camera is up. Enough for rounding, far less than any gap
/// between two surfaces the view draws.
pub const ID_DEPTH_BIAS: DepthBiasState = DepthBiasState {
    constant: 8,
    slope_scale: 1.0,
    clamp: 0.0,
};

/// The clip-from-world matrix the main pass draws with, built the way Bevy
/// builds its view uniform (`bevy_render::view::prepare_view_uniforms`, no
/// temporal jitter): the projection times the full inverse of the view's
/// matrix. An affine inverse in its place gives a matrix a few bits off,
/// and the depths drawn with it miss the main pass's.
pub fn id_clip_from_world(view: &ExtractedView) -> Mat4 {
    view.clip_from_world
        .unwrap_or_else(|| view.clip_from_view * view.world_from_view.to_matrix().inverse())
}

/// Marker attached to the 3D world camera so only it runs the surface ID and
/// outline passes.
#[derive(Component, ExtractComponent, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[extract_app(RenderApp)]
pub struct PixelVistaSurfacePass;

/// Registers the surface ID pass in the render app (no-op in headless tests
/// without `RenderApp`).
pub(crate) fn build_id_pass(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(SURFACE_ID_SHADER_PATH),
            SURFACE_ID_SHADER_SOURCE.as_bytes(),
        );

    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };

    render_app
        .init_resource::<ExtractedSurfaceIdMeshes>()
        .init_resource::<SurfaceIdUniforms>()
        .init_resource::<SpecializedMeshPipelines<SurfaceIdPipeline>>()
        .add_systems(RenderStartup, init_surface_id_pipeline)
        .add_systems(ExtractSchedule, extract_surface_id_meshes)
        .add_systems(
            Render,
            prepare_surface_id_draws.in_set(RenderSystems::PrepareResources),
        )
        .add_systems(
            Core3d,
            surface_id_pass
                .after(Core3dSystems::MainPass)
                .before(Core3dSystems::PostProcess),
        );
}

#[derive(Clone, Copy, ShaderType)]
struct IdViewUniform {
    clip_from_world: Mat4,
    wind: GrassWind,
    water: Vec4,
    origin_texels: IVec2,
    texels_per_metre: f32,
    _pad: u32,
}

#[derive(Clone, Copy, ShaderType)]
struct IdInstanceUniform {
    world_from_local: Mat4,
    object_id: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

struct ExtractedSurfaceMesh {
    mesh_id: AssetId<Mesh>,
    world_from_local: Mat4,
    object_id: u32,
}

#[derive(Resource, Default)]
struct ExtractedSurfaceIdMeshes {
    meshes: Vec<ExtractedSurfaceMesh>,
}

struct PreparedSurfaceDraw {
    mesh_id: AssetId<Mesh>,
    pipeline_id: CachedRenderPipelineId,
    instance_offset: u32,
}

#[derive(Resource, Default)]
struct SurfaceIdUniforms {
    view_uniforms: DynamicUniformBuffer<IdViewUniform>,
    instance_uniforms: DynamicUniformBuffer<IdInstanceUniform>,
    draws: Vec<PreparedSurfaceDraw>,
    view_offsets: Vec<(Entity, u32)>,
}

#[derive(Resource)]
struct SurfaceIdPipeline {
    view_layout: BindGroupLayoutDescriptor,
    instance_layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SurfaceIdPipelineKey {
    has_vertex_color: bool,
    is_grass: bool,
    topology: PrimitiveTopology,
}

impl SpecializedMeshPipeline for SurfaceIdPipeline {
    type Key = SurfaceIdPipelineKey;

    fn specialize(
        &self,
        key: Self::Key,
        layout: &MeshVertexBufferLayoutRef,
    ) -> Result<RenderPipelineDescriptor, SpecializedMeshPipelineError> {
        let mut attrs = vec![Mesh::ATTRIBUTE_POSITION.at_shader_location(0)];
        let mut defs = Vec::new();
        if key.has_vertex_color {
            attrs.push(Mesh::ATTRIBUTE_COLOR.at_shader_location(1));
            defs.push(ShaderDefVal::Bool("HAS_VERTEX_COLOR".into(), true));
        }
        if key.is_grass {
            attrs.push(ATTRIBUTE_BLADE.at_shader_location(2));
            defs.push(ShaderDefVal::Bool("GRASS".into(), true));
        }
        let vertex_layout = layout.0.get_layout(&attrs)?;

        Ok(RenderPipelineDescriptor {
            label: Some("pixel_vista_surface_id_pipeline".into()),
            layout: vec![self.view_layout.clone(), self.instance_layout.clone()],
            vertex: VertexState {
                shader: self.shader.clone(),
                shader_defs: defs.clone(),
                entry_point: Some("vertex".into()),
                buffers: vec![vertex_layout],
                ..default()
            },
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                shader_defs: defs,
                entry_point: Some("fragment".into()),
                targets: vec![Some(ColorTargetState {
                    format: ID_FORMAT,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            primitive: PrimitiveState {
                topology: key.topology,
                cull_mode: None,
                polygon_mode: PolygonMode::Fill,
                ..default()
            },
            depth_stencil: Some(DepthStencilState {
                format: CORE_3D_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: StencilState::default(),
                bias: ID_DEPTH_BIAS,
            }),
            multisample: MultisampleState::default(),
            immediate_size: 0,
            zero_initialize_workgroup_memory: false,
        })
    }
}

fn init_surface_id_pipeline(mut commands: Commands, asset_server: Res<AssetServer>) {
    let view_layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_id_view_layout",
        &BindGroupLayoutEntries::single(
            ShaderStages::VERTEX,
            uniform_buffer::<IdViewUniform>(true),
        ),
    );
    let instance_layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_id_instance_layout",
        &BindGroupLayoutEntries::single(
            ShaderStages::VERTEX,
            uniform_buffer::<IdInstanceUniform>(true),
        ),
    );
    let shader = asset_server.load(format!("embedded://{SURFACE_ID_SHADER_PATH}"));
    commands.insert_resource(SurfaceIdPipeline {
        view_layout,
        instance_layout,
        shader,
    });
}

/// The meshes the ID pass draws, as the main world has them: anything with
/// the surface material, the grass's or an object ID.
type SurfaceIdMeshes<'w, 's> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        &'static GlobalTransform,
        &'static ViewVisibility,
        Option<&'static SurfaceObjectId>,
    ),
    Or<(
        With<MeshMaterial3d<SurfaceMaterial>>,
        With<MeshMaterial3d<GrassMaterial>>,
        With<SurfaceObjectId>,
    )>,
>;

fn extract_surface_id_meshes(
    mut extracted: ResMut<ExtractedSurfaceIdMeshes>,
    query: Extract<SurfaceIdMeshes>,
) {
    extracted.meshes.clear();
    for (mesh, transform, visibility, object_id) in &query {
        if !visibility.get() {
            continue;
        }
        extracted.meshes.push(ExtractedSurfaceMesh {
            mesh_id: mesh.0.id(),
            world_from_local: transform.to_matrix(),
            object_id: u32::from(object_id.map_or(0, |id| id.0)),
        });
    }
}

/// The ID pass's pipeline and the cache it is compiled in.
#[derive(SystemParam)]
struct IdPipeline<'w> {
    pipeline: Res<'w, SurfaceIdPipeline>,
    pipeline_cache: Res<'w, PipelineCache>,
}

/// The GPU device and queue, to write the uniform buffers with.
#[derive(SystemParam)]
struct GpuWriter<'w> {
    render_device: Res<'w, RenderDevice>,
    render_queue: Res<'w, RenderQueue>,
}

/// The uploaded meshes and where their buffers are.
#[derive(SystemParam)]
struct MeshBuffers<'w> {
    meshes: Res<'w, RenderAssets<RenderMesh>>,
    mesh_allocator: Res<'w, MeshAllocator>,
}

fn prepare_surface_id_draws(
    gpu: GpuWriter,
    (extracted, wind, water): (
        Res<ExtractedSurfaceIdMeshes>,
        Res<GrassWind>,
        Res<WaterSeen>,
    ),
    meshes: Res<RenderAssets<RenderMesh>>,
    id: IdPipeline,
    mut pipelines: ResMut<SpecializedMeshPipelines<SurfaceIdPipeline>>,
    mut uniforms: ResMut<SurfaceIdUniforms>,
    views: Query<(Entity, &ExtractedView), With<PixelVistaSurfacePass>>,
) {
    let GpuWriter {
        render_device,
        render_queue,
    } = gpu;
    let IdPipeline {
        pipeline,
        pipeline_cache,
    } = id;
    uniforms.view_uniforms.clear();
    uniforms.instance_uniforms.clear();
    uniforms.draws.clear();
    uniforms.view_offsets.clear();

    for (entity, view) in &views {
        let clip_from_world = id_clip_from_world(view);
        let offset = uniforms.view_uniforms.push(&IdViewUniform {
            clip_from_world,
            wind: *wind,
            water: water.look,
            origin_texels: water.origin_texels,
            texels_per_metre: water.texels_per_metre,
            _pad: 0,
        });
        uniforms.view_offsets.push((entity, offset));
    }

    for item in &extracted.meshes {
        let Some(gpu_mesh) = meshes.get(item.mesh_id) else {
            continue;
        };
        let has_vertex_color = gpu_mesh.layout.0.contains(Mesh::ATTRIBUTE_COLOR);
        let key = SurfaceIdPipelineKey {
            has_vertex_color,
            is_grass: gpu_mesh.layout.0.contains(ATTRIBUTE_BLADE),
            topology: gpu_mesh.primitive_topology(),
        };
        let Ok(pipeline_id) =
            pipelines.specialize(&pipeline_cache, &pipeline, key, &gpu_mesh.layout)
        else {
            continue;
        };
        let instance_offset = uniforms.instance_uniforms.push(&IdInstanceUniform {
            world_from_local: item.world_from_local,
            object_id: item.object_id,
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        });
        uniforms.draws.push(PreparedSurfaceDraw {
            mesh_id: item.mesh_id,
            pipeline_id,
            instance_offset,
        });
    }

    uniforms
        .view_uniforms
        .write_buffer(&render_device, &render_queue);
    uniforms
        .instance_uniforms
        .write_buffer(&render_device, &render_queue);
}

fn surface_id_pass(
    view: ViewQuery<&ViewDepthStencilTexture, With<PixelVistaSurfacePass>>,
    targets: Option<Res<PixelVistaTargets>>,
    gpu_images: Res<RenderAssets<GpuImage>>,
    buffers: MeshBuffers,
    id: IdPipeline,
    uniforms: Res<SurfaceIdUniforms>,
    mut ctx: RenderContext,
) {
    let MeshBuffers {
        meshes,
        mesh_allocator,
    } = buffers;
    let IdPipeline {
        pipeline,
        pipeline_cache,
    } = id;
    let view_entity = view.entity();
    let depth = view.into_inner();

    let Some(targets) = targets else {
        return;
    };
    let Some(id_image) = gpu_images.get(&targets.id) else {
        return;
    };

    let view_offset = uniforms
        .view_offsets
        .iter()
        .find_map(|&(e, offset)| (e == view_entity).then_some(offset));
    let (Some(view_offset), Some(view_binding), Some(instance_binding)) = (
        view_offset,
        uniforms.view_uniforms.binding(),
        uniforms.instance_uniforms.binding(),
    ) else {
        // Still clear the ID target to 0 (sky) even if no surface mesh is drawn.
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("pixel_vista_surface_id_clear"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &id_image.texture_view,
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
        let _ = &mut pass;
        return;
    };

    let render_device = ctx.render_device();
    let view_bind_group = render_device.create_bind_group(
        "pixel_vista_id_view_bind_group",
        &pipeline_cache.get_bind_group_layout(&pipeline.view_layout),
        &BindGroupEntries::single(view_binding),
    );
    let instance_bind_group = render_device.create_bind_group(
        "pixel_vista_id_instance_bind_group",
        &pipeline_cache.get_bind_group_layout(&pipeline.instance_layout),
        &BindGroupEntries::single(instance_binding),
    );

    let pass_descriptor = RenderPassDescriptor {
        label: Some("pixel_vista_surface_id_pass"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: &id_image.texture_view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(Default::default()),
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    };

    let mut render_pass = ctx.command_encoder().begin_render_pass(&pass_descriptor);
    render_pass.set_bind_group(0, &view_bind_group, &[view_offset]);

    for draw in &uniforms.draws {
        let Some(render_pipeline) = pipeline_cache.get_render_pipeline(draw.pipeline_id) else {
            continue;
        };
        let Some(gpu_mesh) = meshes.get(draw.mesh_id) else {
            continue;
        };
        let Some(vertex_slice) = mesh_allocator.mesh_vertex_slice(&draw.mesh_id) else {
            continue;
        };
        render_pass.set_pipeline(render_pipeline);
        render_pass.set_bind_group(1, &instance_bind_group, &[draw.instance_offset]);
        render_pass.set_vertex_buffer(0, *vertex_slice.buffer.slice(..));

        match &gpu_mesh.buffer_info {
            RenderMeshBufferInfo::Indexed {
                index_format,
                count,
            } => {
                let Some(index_slice) = mesh_allocator.mesh_index_slice(&draw.mesh_id) else {
                    continue;
                };
                render_pass.set_index_buffer(*index_slice.buffer.slice(..), *index_format);
                render_pass.draw_indexed(
                    index_slice.range.start..(index_slice.range.start + *count),
                    vertex_slice.range.start as i32,
                    0..1,
                );
            }
            RenderMeshBufferInfo::NonIndexed => {
                render_pass.draw(vertex_slice.range.clone(), 0..1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_id_shader_parses_as_valid_wesl() {
        use bevy::shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal};

        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => Ok(String::new()),
            });
        let shader = Shader::from_wesl(SURFACE_ID_SHADER_SOURCE, SURFACE_ID_SHADER_PATH);
        let id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(10));
        cache.set_shader(id, shader);

        for on in [
            &[][..],
            &["HAS_VERTEX_COLOR"],
            &["HAS_VERTEX_COLOR", "GRASS"],
        ] {
            let defs: Vec<ShaderDefVal> = (on.iter())
                .map(|&def| ShaderDefVal::Bool(def.into(), true))
                .collect();
            let compiled = cache
                .get(0, id, &defs)
                .expect("surface_id.wesl compiles through Bevy's WESL cache");
            assert!(compiled.contains("fn vertex"));
            assert!(compiled.contains("fn fragment"));
        }
    }
}
