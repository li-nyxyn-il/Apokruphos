//! Streaming the far levels: which to build, building them off the main thread, and swapping them in.

use super::*;

/// The finest level drawn under a view going `speed` metres a second, when a
/// batch takes `seconds` to build: fine enough to look like ground, and coarse
/// enough that the view does not run off it before the next is there.
pub(super) fn over_level(speed: f32, seconds: f32, levels: u32) -> u32 {
    let coarsest = OVER_LEVELS.1.min(levels);
    (OVER_LEVELS.0.min(coarsest)..coarsest)
        .find(|&level| level_reach(level) * 0.5 > speed * seconds * 1.5)
        .unwrap_or(coarsest)
}

/// The finest and the coarsest that the finest level under a fast view may be.
/// PLACEHOLDER.
pub(super) const OVER_LEVELS: (u32, u32) = (3, 6);

/// How close two suns are, as the cosine between them, for a level's far
/// shadows to do for both while the view goes by.
pub(super) const SAME_SUN: f32 = 0.995;

/// Sees to the set of levels that takes the place of all those drawn, while
/// the view is carried over the country ([`super::time_lapse`]) and as it comes
/// down. True while it has the far terrain to itself.
pub(super) fn stream_batches(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    far: &mut FarTerrain,
    sight: &BatchSight,
) -> bool {
    let BatchSight {
        ground,
        material,
        origin,
        stream,
        lapse,
        centre,
        near_radius,
        levels,
        sun_dir,
        blooming,
        dt,
    } = *sight;
    let wants_over = lapse.is_some_and(TimeLapse::wants_over);
    if !wants_over && !far.over && far.batch.is_none() {
        return false;
    }
    if let Some(batch) = far.batch.as_mut() {
        batch.seconds += dt;
        // One level a frame goes to the graphics card.
        let mut spawned = false;
        for (key, part) in &mut batch.parts {
            let Part::Building(task) = part else {
                continue;
            };
            if spawned {
                break;
            }
            if let Some(tiles) = check_ready(task) {
                let place = (key.frame, origin);
                let hidden = (tiles, Visibility::Hidden);
                *part = Part::Spawned(spawn_level(commands, meshes, material, place, hidden));
                spawned = true;
            }
        }
        let built = |(_, part): &(BuildKey, Part)| !matches!(part, Part::Building(_));
        // The near ground must be there to fill the hole.
        let filled = batch.over
            || stream.is_some_and(|s| s.streamer.is_ringed(batch.centre.chunk(), near_radius));
        if !spawned && filled && batch.parts.iter().all(built) {
            let batch = far.batch.take().expect("there is a batch");
            far.batch_seconds = batch.seconds;
            far.over = batch.over;
            let mut old: Vec<Entity> = far.drawn.drain(..).flatten().map(|(_, e)| e).collect();
            far.drawn.resize_with(levels as usize, || None);
            for (key, part) in batch.parts {
                let entity = match part {
                    Part::Building(_) => continue,
                    Part::Spawned(entity) => {
                        commands.entity(entity).insert(Visibility::Inherited);
                        entity
                    }
                    Part::Kept(entity) => {
                        old.retain(|&e| e != entity);
                        entity
                    }
                };
                if let Some(slot) = far.drawn.get_mut(key.frame.level as usize - 1) {
                    *slot = Some((key, entity));
                }
            }
            for entity in old {
                commands.entity(entity).despawn();
            }
        }
        return true;
    }
    let frames = if wants_over {
        let lapse = lapse.expect("it wants the coarse ground");
        let velocity = lapse.velocity();
        let speed = velocity.length() as f32 * CELL_METRES;
        // No further on than the way goes.
        let left = lapse.to().map_or(0.0, |to| {
            lapse.at().distance(DVec2::new(to.x.into(), to.y.into()))
        });
        let on = (velocity * f64::from(far.batch_seconds) * 1.3).clamp_length_max(left);
        let first = over_level(speed, far.batch_seconds, levels);
        let at = (lapse.at() + on).round().as_ivec2();
        let frames = over_frames(WorldCell::new(at.x, at.y), first, levels);
        // The levels drawn will do until the view is well on its way across
        // the finest of them.
        let finest = far.drawn.iter().flatten().next().map(|(key, _)| key.frame);
        if let (true, Some(finest)) = (far.over, finest) {
            let here = finest.centre;
            let off = DVec2::new(here.0.into(), here.1.into()).distance(at.as_dvec2());
            let reach = f64::from(level_reach(finest.level) / CELL_METRES);
            if off < reach * 0.3 && finest.level <= first {
                return true;
            }
        }
        (frames, WorldCell::new(at.x, at.y))
    } else {
        (frames(centre, near_radius, levels), centre)
    };
    let (frames, round) = frames;
    let sun = sun_dir.to_array().map(f32::to_bits);
    let parts = frames
        .into_iter()
        .map(|frame| {
            let key = BuildKey {
                frame,
                sun,
                blooming,
            };
            let same = far.drawn.iter().flatten().find(|(drawn, _)| {
                let was = Vec3::from_array(drawn.sun.map(f32::from_bits));
                let as_it_was = (drawn.frame, drawn.blooming) == (frame, blooming);
                as_it_was && was.dot(sun_dir) > SAME_SUN
            });
            match same {
                Some(&(key, entity)) => (key, Part::Kept(entity)),
                None => (key, Part::Building(build_level(key, sun_dir, ground, far))),
            }
        })
        .collect();
    // Anything half built was for the view as it was.
    far.building.iter_mut().for_each(|slot| *slot = None);
    far.ready.iter_mut().for_each(|slot| *slot = None);
    far.batch = Some(Batch {
        over: wants_over,
        centre: round,
        parts,
        seconds: 0.0,
    });
    true
}

/// What [`stream_batches`] goes by.
pub(super) struct BatchSight<'a> {
    ground: &'a Ground,
    material: &'a TerrainMaterial,
    origin: GroundOrigin,
    stream: Option<&'a TerrainStream>,
    lapse: Option<&'a TimeLapse>,
    /// Where the near ground is.
    centre: WorldCell,
    near_radius: i32,
    levels: u32,
    sun_dir: Vec3,
    blooming: Blooming,
    dt: f32,
}

/// Rebuilds the levels whose square or sun has changed, one new build a
/// frame, and swaps each in when it is ready: at once when it has the
/// drawn levels' drop origin, and all together once every level is ready
/// when the drop origin has moved.
pub(crate) fn stream_far_terrain(
    mut commands: Commands,
    view: GroundView,
    far: Option<ResMut<FarTerrain>>,
    lighting: Option<Res<SurfaceLighting>>,
    (settings, world): (Res<Settings>, Option<Res<GameWorld>>),
    (lapse, time): (Option<Res<TimeLapse>>, Option<Res<Time>>),
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let GroundView {
        ground,
        material,
        origin,
        stream,
        focus,
    } = view;
    let (Some(ground), Some(focus), Some(origin), Some(mut far), Some(material)) =
        (ground, focus, origin, far, material)
    else {
        return;
    };
    let far = &mut *far;
    let graphics = settings.graphics();
    let levels = graphics.far_levels as usize;
    let sun_dir = lighting.map_or(PLACEHOLDER_SUN_DIR.normalize(), |l| l.sun_dir);
    let blooming = world.map_or([false; 2], |world| blooming(world.0.date.day_of_year));
    let near_radius = (stream.as_ref())
        .and_then(|stream| stream.near_radius)
        .unwrap_or(graphics.near_radius);
    let centre = (lapse.as_deref())
        .and_then(TimeLapse::ground_cell)
        .unwrap_or(focus.cell);
    let sight = BatchSight {
        ground: &ground,
        material: &material,
        origin: *origin,
        stream: stream.as_deref(),
        lapse: lapse.as_deref(),
        centre,
        near_radius,
        levels: graphics.far_levels,
        sun_dir,
        blooming,
        dt: time.map_or(0.0, |time| time.delta_secs()),
    };
    if stream_batches(&mut commands, &mut meshes, far, &sight) {
        return;
    }
    // The levels past a render distance just made shorter.
    for (_, level) in far.drawn.drain(levels.min(far.drawn.len())..).flatten() {
        commands.entity(level).despawn();
    }
    far.drawn.resize_with(levels, || None);
    far.building.resize_with(levels, || None);
    far.ready.resize_with(levels, || None);
    for level in 0..levels {
        let Some((key, task)) = far.building[level].as_mut() else {
            continue;
        };
        let Some(mesh) = check_ready(task) else {
            continue;
        };
        let key = *key;
        far.building[level] = None;
        far.ready[level] = Some((key, mesh));
    }
    let sun = sun_dir.to_array().map(f32::to_bits);
    let wanted: Vec<BuildKey> = frames(centre, near_radius, graphics.far_levels)
        .into_iter()
        .map(|frame| BuildKey {
            frame,
            sun,
            blooming,
        })
        .collect();
    let new_drop = wanted[0].frame.drop_origin;
    let drawn_drop = far
        .drawn
        .iter()
        .flatten()
        .map(|(key, _)| key.frame.drop_origin)
        .next();
    let ready: Vec<Option<(i32, i32)>> = far
        .ready
        .iter()
        .map(|ready| ready.as_ref().map(|(key, _)| key.frame.drop_origin))
        .collect();
    for (level, swap) in swaps(drawn_drop, &ready, new_drop).into_iter().enumerate() {
        match swap {
            Swap::Hold => {}
            Swap::Discard => far.ready[level] = None,
            Swap::Draw => {
                let Some((key, tiles)) = far.ready[level].take() else {
                    continue;
                };
                let place = (key.frame, *origin);
                let shown = (tiles, Visibility::Inherited);
                let entity = spawn_level(&mut commands, &mut meshes, &material, place, shown);
                if let Some((_, old)) = far.drawn[level].replace((key, entity)) {
                    commands.entity(old).despawn();
                }
            }
        }
    }
    for (level, key) in wanted.into_iter().enumerate() {
        let has = |slot: Option<BuildKey>| slot == Some(key);
        if has(far.drawn[level].map(|(k, _)| k))
            || has(far.building[level].as_ref().map(|(k, _)| *k))
            || has(far.ready[level].as_ref().map(|(k, _)| *k))
        {
            continue;
        }
        let task = build_level(key, sun_dir, &ground, far);
        far.building[level] = Some((key, task));
        break;
    }
}
