//! The strategy camera and which meshes each view shows.

use super::super::woods::WoodsTile;
use super::*;

/// The ground's origin and the canvas the strategy camera draws to.
#[derive(SystemParam)]
pub(crate) struct StrategyCanvas<'w> {
    origin: Option<Res<'w, GroundOrigin>>,
    size: Res<'w, CanvasSize>,
    guard: Res<'w, CanvasGuard>,
    sheet: Option<Res<'w, SheetImage>>,
    held: Res<'w, HeldMap>,
}

/// Which entities `world_cameras` reads.
pub(super) type WorldCamerasFilter = (With<WorldCamera>, Without<ParchmentCamera>);

/// What `parchment_cameras` reads of each entity.
pub(super) type ParchmentCamerasData = (
    &'static mut Camera,
    &'static mut Transform,
    &'static mut Projection,
    &'static mut RenderTarget,
);

/// Which entities `parchment_cameras` reads.
pub(super) type ParchmentCamerasFilter = (With<ParchmentCamera>, Without<WorldCamera>);

/// The world camera and the parchment camera.
#[derive(SystemParam)]
pub(crate) struct StrategyCameras<'w, 's> {
    world_cameras: Query<
        'w,
        's,
        (
            &'static mut Camera,
            &'static mut Transform,
            &'static mut Projection,
        ),
        WorldCamerasFilter,
    >,
    parchment_cameras: Query<'w, 's, ParchmentCamerasData, ParchmentCamerasFilter>,
}

/// Which entities `explore_meshes` reads.
pub(super) type ExploreMeshesFilter = (
    Or<(With<TerrainChunk>, With<FarLevel>, With<WoodsTile>)>,
    Without<StrategyTerrain>,
    Without<StrategyRoadMesh>,
    Without<StrategyPlaceToken>,
    Without<StrategyPartyToken>,
);

/// Which entities `strategy_meshes` reads.
pub(super) type StrategyMeshesFilter = (
    Or<(
        With<StrategyTerrain>,
        With<StrategyRoadMesh>,
        With<StrategyPlaceToken>,
        With<StrategyPartyToken>,
    )>,
    Without<TerrainChunk>,
    Without<FarLevel>,
);

/// The walked ground's meshes and the strategy map's, one shown at a time.
#[derive(SystemParam)]
pub(crate) struct ViewMeshVisibility<'w, 's> {
    explore_meshes: Query<'w, 's, &'static mut Visibility, ExploreMeshesFilter>,
    strategy_meshes: Query<'w, 's, &'static mut Visibility, StrategyMeshesFilter>,
}

/// Places the 3D orthographic `WorldCamera` and the held sheet's 2D
/// `ParchmentCamera`, snaps them to whole canvas pixels with zero canvas
/// slide, and keeps explore/strategy visibility mutually exclusive. Behind a
/// sheet that fills the screen the world is not drawn at all.
pub(crate) fn place_strategy_camera(
    strategy: Res<StrategyView>,
    strategy_canvas: StrategyCanvas,
    mut shift: ResMut<CanvasSubPixel>,
    strategy_cameras: StrategyCameras,
    view_mesh_visibility: ViewMeshVisibility,
) {
    let ViewMeshVisibility {
        mut explore_meshes,
        mut strategy_meshes,
    } = view_mesh_visibility;
    let StrategyCameras {
        mut world_cameras,
        mut parchment_cameras,
    } = strategy_cameras;
    let StrategyCanvas {
        origin,
        size,
        guard,
        sheet,
        held,
    } = strategy_canvas;
    let show_explore = !strategy.active;
    let show_3d_strategy = strategy.active && !strategy.parchment;
    let show_parchment = held.shows();

    let explore_vis = if show_explore {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut vis in &mut explore_meshes {
        vis.set_if_neq(explore_vis);
    }

    let strat_vis = if show_3d_strategy {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut vis in &mut strategy_meshes {
        vis.set_if_neq(strat_vis);
    }

    for (mut camera, mut transform, mut projection, mut target) in &mut parchment_cameras {
        if camera.is_active != show_parchment {
            camera.is_active = show_parchment;
        }
        if let Some(sheet) = sheet.as_deref() {
            if !matches!(&*target, RenderTarget::Image(img) if img.handle == sheet.0) {
                *target = RenderTarget::from(sheet.0.clone());
            }
        }
        if show_parchment {
            let at = map_to_world(snapped_map_centre(&strategy));
            if transform.translation.truncate() != at {
                transform.translation = at.extend(transform.translation.z);
            }
            let image_size = guard.image_size(size.0);
            let scale = strategy.zoom.map_scale();
            if !projection_matches(&projection, image_size, scale) {
                fit_projection(&mut projection, image_size, scale);
            }
        }
    }

    if !strategy.active {
        for (mut camera, ..) in &mut world_cameras {
            if !camera.is_active {
                camera.is_active = true;
            }
        }
        return;
    }

    // Strategy view is active: snap on whole canvas pixels, zero guard slide.
    shift.set_if_neq(CanvasSubPixel(Vec2::ZERO));

    let origin = origin
        .map(|o| *o)
        .unwrap_or(GroundOrigin(varif_core::ChunkCoord::new(0, 0)));
    let snapped = snapped_map_centre(&strategy);
    let wanted_transform = Transform {
        translation: map_to_world_pos(snapped, STRATEGY_CAMERA_Y, origin),
        rotation: top_down_rotation(),
        ..default()
    };
    let wanted_ortho = strategy_projection(size.0, *guard, strategy.zoom);

    for (mut camera, mut transform, mut projection) in &mut world_cameras {
        if camera.is_active != show_3d_strategy {
            camera.is_active = show_3d_strategy;
        }
        if *transform != wanted_transform {
            *transform = wanted_transform;
        }
        let image_size = guard.image_size(size.0).as_vec2();
        let same = matches!(
            &*projection,
            Projection::Orthographic(current)
                if current.scale == wanted_ortho.scale
                    && matches!(
                        current.scaling_mode,
                        ScalingMode::Fixed { width, height }
                            if width == image_size.x && height == image_size.y
                    )
                    && current.near == wanted_ortho.near
                    && current.far == wanted_ortho.far
        );
        if !same {
            *projection = Projection::Orthographic(wanted_ortho.clone());
        }
    }
}
