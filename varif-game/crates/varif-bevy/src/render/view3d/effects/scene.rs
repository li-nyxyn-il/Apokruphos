//! Main-world effects systems: setting the scene down and filling each frame's uniform.

use super::*;

/// Sets down the placeholder effects when a new ground is built.
pub(crate) fn place_effects_scene(
    mut commands: Commands,
    ground: Option<Res<crate::render::view3d::ground::Ground>>,
    focus: Option<Res<ViewFocus>>,
    world: Option<Res<crate::game::GameWorld>>,
    mut placed_for: Local<Option<u32>>,
) {
    let (Some(ground), Some(focus)) = (ground, focus) else {
        return;
    };
    if *placed_for == Some(ground.generation) {
        return;
    }
    *placed_for = Some(ground.generation);
    commands.insert_resource(EffectsScene {
        torches: town_torches(&ground.gen, focus.cell),
        chimneys: world.map_or_else(Vec::new, |world| {
            town_chimneys(&world.0, &ground.gen, focus.cell)
        }),
        ..placeholder_scene(focus.cell)
    });
}

/// The height of `cell`'s ground, in metres, if its chunk is loaded.
pub(super) fn cell_height(stream: &TerrainStream, cell: WorldCell) -> Option<f32> {
    let chunk = stream.streamer.chunk(cell.chunk())?;
    let (x, y) = cell.in_chunk();
    Some(f32::from(chunk.height(x, y)) * STEP_HEIGHT)
}

/// What [`update_effects_frame`] sees the scene by: the light, the sky,
/// the camera and the clock.
#[derive(SystemParam)]
pub(crate) struct FrameSetting<'w> {
    lighting: Res<'w, SurfaceLighting>,
    light: Res<'w, LightingState>,
    keys: Res<'w, LightingKeys>,
    sky: Option<Res<'w, SkyLight>>,
    rig: Res<'w, CameraRig>,
    time: Res<'w, Time>,
}

/// Builds this frame's [`EffectsFrame`]: the scene placed from the floating
/// origin on the loaded ground, the sun, and the fire's flicker step.
pub(crate) fn update_effects_frame(
    mut commands: Commands,
    scene: Option<Res<EffectsScene>>,
    ground: GroundView,
    setting: FrameSetting,
    holders: ViewHolders,
    frame: Option<ResMut<EffectsFrame>>,
    mut palette: Local<Option<Palette>>,
) {
    let GroundView { origin, stream, .. } = ground;
    let FrameSetting {
        lighting,
        light,
        keys,
        sky,
        rig,
        time,
    } = setting;
    let strategy = holders.strategy;
    let palette = palette.get_or_insert_with(Palette::bundled);
    let in_strategy = strategy.is_some_and(|s| s.active);
    let (scene, origin) = match (scene, origin) {
        (Some(scene), Some(origin)) => (Some(scene), Some(*origin)),
        _ => (None, None),
    };
    let stream = stream.as_deref();
    let at = |cell: WorldCell| -> Option<Vec3> {
        let origin = origin?;
        let height = stream.and_then(|stream| cell_height(stream, cell))?;
        let mut p = cell_position(cell, 0.0, origin);
        p.y = height;
        Some(p)
    };
    let mut fires = Vec::new();
    let mut smokes = Vec::new();
    let mut fog = None;
    let torches_lit = sky.as_ref().is_some_and(|sky| sky.torches_lit);
    if !in_strategy {
        if let Some(scene) = &scene {
            let lit: &[FireSpot] = if torches_lit { &scene.torches } else { &[] };
            for fire in scene.fires.iter().chain(lit).take(MAX_FIRES) {
                if let Some(base) = at(fire.cell) {
                    fires.push((base + Vec3::Y * fire.lift, fire.radius, fire.height));
                }
            }
            if let Some(minute) = sky.as_ref().map(|sky| sky.time.minute) {
                for chimney in scene.chimneys.iter().filter(|c| c.smoking(minute)) {
                    if let Some(base) = at(chimney.cell) {
                        smokes.push(base + Vec3::Y * CHIMNEY_LIFT);
                    }
                }
            }
            if let Some(bank) = scene.fog {
                if let Some(floor) = at(bank.cell) {
                    let lo = floor - Vec3::new(bank.half.x, 1.0, bank.half.y);
                    let hi = floor + Vec3::new(bank.half.x, bank.height, bank.half.y);
                    fog = Some((lo, hi, bank.density));
                }
            }
        }
    }
    let rows = EffectRows::new(palette);
    let rows = match &sky {
        Some(sky) => rows.with_sun(palette, &sky.sun_colour),
        None => rows,
    };
    let haze_bands = if in_strategy {
        [NO_SURFACE; 4]
    } else {
        sky.as_ref().map_or(HAZE_BANDS, |sky| sky.haze_bands)
    };
    let time_step = (time.elapsed_secs() * FIRE_STEPS_PER_SECOND) as u32;
    let file = &keys.0;
    let wanted = EffectsFrame {
        // The sun disc and haze follow the sun at the whole minute; the
        // surfaces' light steps (and is opposite the sun at night).
        sun_dir: sky
            .as_ref()
            .map_or(lighting.sun_dir, |sky| sky.sun_dir)
            .normalize_or(Vec3::Y),
        fog,
        fires,
        dome_cell: rig.fov_degrees().to_radians() / crate::render::view3d::CANVAS_3D.x as f32,
        time_step,
        sun_pos: rows.sun_pos(palette),
        rows,
        stars: sky.as_ref().map_or_else(Vec::new, |sky| {
            let turned = |star| twinkle(star, time_step, file.stars.twinkle_share);
            sky.stars.iter().map(|s| (s.dir, turned(s))).collect()
        }),
        haze_bands,
        smokes,
        light: if in_strategy {
            LightingState::clear_day(file)
        } else {
            *light
        },
        star_colours: [file.stars.colour, file.stars.twinkle_colour].map(linear),
        moon_colours: [file.moon.disc, file.moon.shade].map(linear),
        smoke_lean: smoke_lean(sky.as_ref().and_then(|sky| sky.weather)),
    };
    match frame {
        Some(mut frame) => {
            frame.set_if_neq(wanted);
        }
        None => commands.insert_resource(wanted),
    }
}
