//! Render-world effects passes: the pipelines, the effects pass and the composite.

use super::*;

/// The passes that fill the EFFECTS target and lay it over the scene:
/// whatever else is drawn into it goes between the two.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EffectsStep {
    Volumes,
    Composite,
}

/// Registers the effects and composite passes (no-op in headless tests
/// without `RenderApp`).
pub(crate) fn build_effects_passes(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(EFFECTS_SHADER_PATH),
            EFFECTS_SHADER_SOURCE.as_bytes(),
        );
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .add_systems(RenderStartup, init_effects_pipelines)
        .add_systems(
            Render,
            prepare_composite_pipelines.in_set(RenderSystems::Prepare),
        )
        .add_systems(
            Core3d,
            (
                effects_pass.in_set(EffectsStep::Volumes),
                composite_pass.in_set(EffectsStep::Composite),
            )
                .chain()
                .in_set(Core3dSystems::PostProcess)
                .after(SurfacePostSet)
                .before(bloom),
        );
}

#[derive(Resource)]
pub(super) struct EffectsPipelines {
    effects_layout: BindGroupLayoutDescriptor,
    effects: CachedRenderPipelineId,
    composite_layout: BindGroupLayoutDescriptor,
    composite: Variants<RenderPipeline, CompositeSpecializer>,
}

pub(super) struct CompositeSpecializer;

#[derive(Clone, Copy, PartialEq, Eq, Hash, SpecializerKey)]
pub(super) struct CompositeKey {
    target_format: TextureFormat,
}

impl Specializer<RenderPipeline> for CompositeSpecializer {
    type Key = CompositeKey;

    fn specialize(
        &self,
        key: Self::Key,
        descriptor: &mut RenderPipelineDescriptor,
    ) -> Result<Canonical<Self::Key>, BevyError> {
        descriptor.fragment_mut()?.set_target(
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
pub(super) struct CompositePipelineId(CachedRenderPipelineId);

pub(super) fn fragment(
    shader: Handle<Shader>,
    entry: &'static str,
    format: TextureFormat,
) -> FragmentState {
    FragmentState {
        shader,
        entry_point: Some(entry.into()),
        targets: vec![Some(ColorTargetState {
            format,
            blend: None,
            write_mask: ColorWrites::ALL,
        })],
        ..default()
    }
}

pub(super) fn init_effects_pipelines(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fullscreen_shader: Res<FullscreenShader>,
    pipeline_cache: Res<PipelineCache>,
) {
    let shader: Handle<Shader> = asset_server.load(format!("embedded://{EFFECTS_SHADER_PATH}"));
    let effects_layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_effects_layout",
        &BindGroupLayoutEntries::with_indices(
            ShaderStages::FRAGMENT,
            (
                (0, uniform_buffer::<EffectsUniform>(false)),
                (
                    1,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
                (2, texture_2d(TextureSampleType::Depth)),
                (
                    7,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
            ),
        ),
    );
    let composite_layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_composite_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer::<EffectsUniform>(false),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Depth),
                texture_2d(TextureSampleType::Uint),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: false }),
            ),
        ),
    );
    let effects = pipeline_cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("pixel_vista_effects_pipeline".into()),
        layout: vec![effects_layout.clone()],
        vertex: fullscreen_shader.to_vertex_state(),
        fragment: Some(fragment(shader.clone(), "effects_fragment", EFFECTS_FORMAT)),
        ..default()
    });
    let composite = RenderPipelineDescriptor {
        label: Some("pixel_vista_composite_pipeline".into()),
        layout: vec![composite_layout.clone()],
        vertex: fullscreen_shader.to_vertex_state(),
        fragment: Some(fragment(
            shader,
            "composite_fragment",
            TextureFormat::Rgba8UnormSrgb,
        )),
        ..default()
    };
    commands.insert_resource(EffectsPipelines {
        effects_layout,
        effects,
        composite_layout,
        composite: Variants::new(CompositeSpecializer, composite),
    });
}

pub(super) fn prepare_composite_pipelines(
    mut commands: Commands,
    pipeline_cache: Res<PipelineCache>,
    mut pipelines: ResMut<EffectsPipelines>,
    views: Query<(Entity, &ExtractedView), With<PixelVistaSurfacePass>>,
) -> Result<(), BevyError> {
    for (entity, view) in &views {
        let id = pipelines.composite.specialize(
            &pipeline_cache,
            CompositeKey {
                target_format: view.target_format,
            },
        )?;
        commands.entity(entity).insert(CompositePipelineId(id));
    }
    Ok(())
}

pub(super) fn effects_pass(
    view: ViewQuery<(&ExtractedView, &ViewPrepassTextures), With<PixelVistaSurfacePass>>,
    pass: PassInputs,
    frame: Option<Res<EffectsFrame>>,
    pipelines: Option<Res<EffectsPipelines>>,
    mut ctx: RenderContext,
) {
    let PassInputs {
        targets,
        palette_gpu,
        gpu_images,
        pipeline_cache,
        render_queue,
    } = pass;
    let (extracted_view, prepass) = view.into_inner();
    let (Some(targets), Some(palette_gpu), Some(frame), Some(pipelines)) =
        (targets, palette_gpu, frame, pipelines)
    else {
        return;
    };
    let Some(pipeline) = pipeline_cache.get_render_pipeline(pipelines.effects) else {
        return;
    };
    let Some(depth) = prepass.depth_only_view() else {
        return;
    };
    let (Some(effects), Some(veil), Some(ramps)) = (
        gpu_images.get(&targets.effects),
        gpu_images.get(&targets.veil),
        gpu_images.get(&palette_gpu.ramps),
    ) else {
        return;
    };
    let mut uniform = UniformBuffer::from(EffectsUniform::new(
        &frame,
        extracted_view.clip_from_view.inverse(),
        extracted_view.world_from_view.to_matrix(),
    ));
    uniform.write_buffer(ctx.render_device(), &render_queue);
    let Some(uniform) = uniform.binding() else {
        return;
    };
    let bind_group = ctx.render_device().create_bind_group(
        "pixel_vista_effects_bind_group",
        &pipeline_cache.get_bind_group_layout(&pipelines.effects_layout),
        &BindGroupEntries::with_indices((
            (0, uniform),
            (1, &ramps.texture_view),
            (2, depth),
            (7, &veil.texture_view),
        )),
    );
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("pixel_vista_effects_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &effects.texture_view,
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
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
}

pub(super) fn composite_pass(
    view: ViewQuery<
        (
            &ExtractedView,
            &ViewTarget,
            &ViewPrepassTextures,
            &CompositePipelineId,
        ),
        With<PixelVistaSurfacePass>,
    >,
    pass: PassInputs,
    frame: Option<Res<EffectsFrame>>,
    debug: Option<Res<LightingDebug>>,
    pipelines: Option<Res<EffectsPipelines>>,
    mut ctx: RenderContext,
) {
    // The albedo view is the surfaces alone.
    if debug.is_some_and(|d| *d == LightingDebug::Albedo) {
        return;
    }
    let PassInputs {
        targets,
        palette_gpu,
        gpu_images,
        pipeline_cache,
        render_queue,
    } = pass;
    let (extracted_view, view_target, prepass, pipeline_id) = view.into_inner();
    let (Some(targets), Some(palette_gpu), Some(frame), Some(pipelines)) =
        (targets, palette_gpu, frame, pipelines)
    else {
        return;
    };
    let Some(pipeline) = pipeline_cache.get_render_pipeline(pipeline_id.0) else {
        return;
    };
    let Some(depth) = prepass.depth_only_view() else {
        return;
    };
    let (Some(id), Some(effects), Some(stars), Some(veil), Some(ramps)) = (
        gpu_images.get(&targets.id),
        gpu_images.get(&targets.effects),
        gpu_images.get(&targets.stars),
        gpu_images.get(&targets.veil),
        gpu_images.get(&palette_gpu.ramps),
    ) else {
        return;
    };
    let mut uniform = UniformBuffer::from(EffectsUniform::new(
        &frame,
        extracted_view.clip_from_view.inverse(),
        extracted_view.world_from_view.to_matrix(),
    ));
    uniform.write_buffer(ctx.render_device(), &render_queue);
    let Some(uniform) = uniform.binding() else {
        return;
    };
    let post_process = view_target.post_process_write();
    let bind_group = ctx.render_device().create_bind_group(
        "pixel_vista_composite_bind_group",
        &pipeline_cache.get_bind_group_layout(&pipelines.composite_layout),
        &BindGroupEntries::sequential((
            uniform,
            &ramps.texture_view,
            depth,
            &id.texture_view,
            post_process.source,
            &effects.texture_view,
            &stars.texture_view,
            &veil.texture_view,
        )),
    );
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("pixel_vista_composite_pass"),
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
        });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
}
