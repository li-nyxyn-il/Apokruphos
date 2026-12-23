use super::super::ground::tests::slice_ground;
use super::super::surface::{SURFACE_ID_GROUND, SURFACE_ID_OBJECT_BASE, SURFACE_ID_WATER};
use super::path::Limits;
use super::report::Times;
use super::score::Shimmer;
use super::*;
use crate::render::camera::perspective_projection;
use crate::render::palette::oklab;
use bevy::camera::CameraProjection;
use bevy::math::DVec3;

const SIZE: UVec2 = UVec2::new(32, 18);
const GUARD: u32 = 2;
/// The shown pixels of a picture of [`SIZE`].
const SHOWN: f64 = 28.0 * 14.0;

const GREY: [u8; 3] = [100, 100, 100];
const WHITE: [u8; 3] = [255, 255, 255];
const RED: [u8; 3] = [200, 40, 40];

/// A grey picture of surface `id`, with `spot` at one pixel.
fn grey_with(spot: [u8; 3], id: u16) -> Picture {
    let count = SIZE.element_product() as usize;
    let mut rgb = vec![GREY; count];
    rgb[9 * SIZE.x as usize + 16] = spot;
    Picture::new(
        (SIZE, GUARD),
        rgb,
        vec![id; count],
        vec![0.1; count],
        DMat4::IDENTITY,
    )
}

/// A pixel that changes for good only counts as changed; one that is back
/// within three frames flickers, and sparkles when it was a lone bright one.
/// What moves by itself counts as nothing.
#[test]
fn a_pixel_that_changes_back_flickers() {
    let one = 100.0 / SHOWN;
    let counts = |s: Shimmer| (s.changed, s.flicker, s.sparkles);
    for (case, spots, id, expected) in [
        ("still", vec![GREY; 4], SURFACE_ID_GROUND, (0.0, 0.0, 0)),
        (
            "changed for good",
            vec![GREY, GREY, RED],
            SURFACE_ID_GROUND,
            (one, 0.0, 0),
        ),
        (
            "back after one frame",
            vec![GREY, WHITE, GREY],
            SURFACE_ID_GROUND,
            (one, one, 1),
        ),
        (
            "back after two",
            vec![GREY, WHITE, WHITE, GREY],
            SURFACE_ID_GROUND,
            (one, one, 1),
        ),
        (
            "back from a dull colour",
            vec![WHITE, GREY, WHITE],
            SURFACE_ID_GROUND,
            (one, one, 0),
        ),
        (
            "water",
            vec![GREY, WHITE, GREY],
            SURFACE_ID_WATER,
            (0.0, 0.0, 0),
        ),
        (
            "a creature",
            vec![GREY, WHITE, GREY],
            SURFACE_ID_OBJECT_BASE,
            (0.0, 0.0, 0),
        ),
    ] {
        let pictures: Vec<Picture> = spots.into_iter().map(|c| grey_with(c, id)).collect();
        let (now, before) = pictures.split_last().unwrap();
        let before: Vec<&Picture> = before.iter().collect();
        assert_eq!(
            counts(shimmer(&before, now, |_| ()).unwrap()),
            expected,
            "{case}"
        );
    }
    assert_eq!(
        shimmer(&[], &grey_with(GREY, 1), |_| ()),
        None,
        "the first frame"
    );
}

/// A wall of coloured panes ten metres off, or the sky painted with them,
/// from `at` and turned by `yaw`.
fn panes(at: Vec3, yaw: f32, is_sky: bool, colours: [[u8; 3]; 2]) -> Picture {
    let view = Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw));
    let clip_from_view = perspective_projection(UVec2::new(28, 14), CanvasGuard(GUARD))
        .get_clip_from_view()
        .as_dmat4();
    let clip_from_world = clip_from_view * view.to_matrix().as_dmat4().inverse();
    let world_from_clip = clip_from_world.inverse();
    let (mut rgb, mut depth) = (Vec::new(), Vec::new());
    for y in 0..SIZE.y {
        for x in 0..SIZE.x {
            let ndc = |d: f64| {
                DVec3::new(
                    2.0 * (f64::from(x) + 0.5) / f64::from(SIZE.x) - 1.0,
                    1.0 - 2.0 * (f64::from(y) + 0.5) / f64::from(SIZE.y),
                    d,
                )
            };
            let way = world_from_clip.project_point3(ndc(0.5)) - at.as_dvec3();
            let on_wall = at.as_dvec3() + way * ((-10.0 - f64::from(at.z)) / way.z);
            let across = if is_sky {
                20.0 * way.x.atan2(-way.z)
            } else {
                on_wall.x
            };
            rgb.push(colours[(across / 3.0).floor().rem_euclid(2.0) as usize]);
            depth.push(if is_sky {
                0.0
            } else {
                clip_from_world.project_point3(on_wall).z as f32
            });
        }
    }
    let ids = vec![u16::from(!is_sky); rgb.len()];
    Picture::new((SIZE, GUARD), rgb, ids, depth, clip_from_world)
}

/// A camera that moves or turns changes the picture, and all of it is
/// explained by the move; a surface that changes its own colour is not.
#[test]
fn a_move_explains_what_it_changes() {
    let start = panes(Vec3::ZERO, 0.0, false, [GREY, RED]);
    for (case, now) in [
        (
            "a step aside",
            panes(Vec3::new(1.3, 0.2, 0.0), 0.0, false, [GREY, RED]),
        ),
        (
            "a step ahead",
            panes(Vec3::NEG_Z * 2.0, 0.0, false, [GREY, RED]),
        ),
        ("a turn", panes(Vec3::ZERO, 0.08, false, [GREY, RED])),
    ] {
        let found = shimmer(&[&start], &now, |_| ()).unwrap();
        assert!(found.changed > 1.0, "{case}: {found:?}");
        assert_eq!(found.unexplained, 0.0, "{case}");
    }
    let sky = panes(Vec3::ZERO, 0.0, true, [GREY, RED]);
    let turned = panes(Vec3::ZERO, 0.08, true, [GREY, RED]);
    let found = shimmer(&[&sky], &turned, |_| ()).unwrap();
    assert!(found.changed > 1.0);
    assert_eq!(found.unexplained, 0.0, "the sky");

    let swapped = panes(Vec3::X * 1.3, 0.0, false, [WHITE, RED]);
    let found = shimmer(&[&start], &swapped, |_| ()).unwrap();
    assert!((30.0..70.0).contains(&found.unexplained), "{found:?}");
}

/// The quick OKLab is the palette's.
#[test]
fn the_colours_are_told_apart_as_the_palette_does() {
    for rgb in [[0, 0, 0], WHITE, GREY, RED, [3, 9, 200], [17, 250, 90]] {
        let quick = score::oklab(rgb);
        for (quick, exact) in quick.iter().zip(oklab(rgb)) {
            assert!((f64::from(*quick) - exact).abs() < 1e-4, "{rgb:?}");
        }
    }
}

/// Every path stands on the real ground: the walk past the wall keeps on
/// open cells with the wall in the next one, and each path goes as far and
/// turns as much as it says.
#[test]
fn the_paths_keep_to_the_ground_they_name() {
    let gen = slice_ground();
    for path in PATHS {
        let start = stand(&gen, path.spot).expect("the ground has the spot");
        let (from, _, first) = path.at(start, 0);
        let (to, offset, last) = path.at(start, path.frames());
        assert_eq!(from, start.cell, "{}", path.id);
        let moved = (IVec2::new(to.x - from.x, to.y - from.y).as_vec2() + offset) * 2.0;
        let far = path.ahead.hypot(path.right) * path.seconds;
        assert!((moved.length() - far).abs() < 0.01, "{}", path.id);
        let turned = (last.yaw - first.yaw - path.turn * path.seconds).rem_euclid(360.0);
        assert!(turned.min(360.0 - turned) < 0.01, "{}", path.id);
        if path.spot == Spot::Wall {
            let stamp = gen
                .stamps
                .stamps
                .iter()
                .find(|s| s.place == path::PLACE)
                .unwrap();
            for frame in 0..=path.frames() {
                let (cell, offset, _) = path.at(start, frame);
                let right = start.heading.to_radians();
                let wall = cell.offset(right.cos().round() as i32, right.sin().round() as i32);
                assert_eq!(stamp.walkable_at(cell), Some(true), "frame {frame}");
                assert_eq!(stamp.walkable_at(wall), Some(false), "frame {frame}");
                let aside = offset.dot(Vec2::new(right.cos(), right.sin()));
                assert!(aside.abs() < 1e-3, "a metre from the wall");
            }
        }
    }
}

/// The report gives the average, the 99th percentile and the worst frame,
/// and says which paths are over their limits.
#[test]
fn the_report_names_the_slow_frames_and_the_paths_over_their_limits() {
    let times = |times: &[f64]| Times::of(times.iter().copied());
    let mut hundreds = vec![10.0; 198];
    hundreds.extend([30.0, 50.0]);
    let of_200 = times(&hundreds);
    assert_eq!((of_200.p99, of_200.worst), (10.0, 50.0));
    assert!((of_200.average - 10.3).abs() < 1e-9);
    assert_eq!(times(&[7.0]).p99, 7.0);
    assert_eq!(times(&[]), Times::default());

    let limits = Limits {
        changed: None,
        flicker: Some(1.0),
        unexplained: Some(4.0),
    };
    let measured = |flicker, in_palette| Measured {
        times: vec![10.0, 12.0],
        shimmer: vec![Shimmer {
            changed: 50.0,
            flicker,
            ..default()
        }],
        in_palette: Some(in_palette),
        flickers: std::array::from_fn(|kind| [30, 0, 0, 10].get(kind).copied().unwrap_or(0)),
    };
    assert!(measured(1.0, 100.0).over(&limits).is_empty());
    assert_eq!(measured(1.1, 99.9).over(&limits), ["flicker", "palette"]);

    let path = Path { limits, ..PATHS[2] };
    let paths = [(path, measured(1.1, 100.0))];
    let passes = [("shadows", (30.0, 10)), ("sky", (50.0, 10))]
        .map(|(part, took)| (part.to_string(), took))
        .into();
    let text = report("- a machine", &paths, &[40.0], &passes);
    assert!(text.contains("| sky | 5.00 |\n| shadows | 3.00 |\n"));
    assert!(
        text.contains("| T1 | the first path again, after the others | 40.00 | 40.00 | 40.00 |")
    );
    assert!(text.contains("average 11.00 ms, 99th percentile 12.00 ms, worst 12.00 ms"));
    assert!(
        text.contains("| T1 | 50.00 | 1.10 (1) | 0.00 (4) | 0 | 100.00 (100) | sky 75 %, road 25 % | over: flicker |")
    );
    assert_eq!(
        frames_csv(&paths).lines().skip(1).collect::<Vec<_>>(),
        ["T1,0,10.000,,,,", "T1,1,12.000,50.0000,1.1000,0.0000,0"]
    );
}

/// A picture read back has its padded rows cut to size.
#[test]
fn padded_rows_are_cut_to_the_picture() {
    let data: Vec<u8> = [1u16, 2, 99, 99, 3, 4, 99, 99]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(
        pixels(&data, UVec2::new(2, 2), u16::from_le_bytes),
        [1, 2, 3, 4]
    );
}

/// The trials play both still views and the orbit, on the ground the whole
/// capture plays them on.
#[test]
fn the_trials_play_short_paths_of_the_capture() {
    let paths = trial_paths();
    let ids: Vec<&str> = paths.iter().map(|path| path.id).collect();
    assert_eq!(ids, ["S0-third", "S0-first", "R1"]);
    assert!(paths.iter().map(Path::frames).sum::<u32>() <= 300);
}

/// The wide-bias trial starts the key light's shadows farther off, and leaves
/// other lights alone.
#[test]
fn the_wide_bias_is_the_key_lights() {
    let mut world = World::new();
    let key = (world.spawn((DirectionalLight::default(), KeyLight))).id();
    let other = world.spawn(DirectionalLight::default()).id();
    world.run_system_cached(widen_the_bias).unwrap();
    let bias = |light| {
        let light = world.get::<DirectionalLight>(light).unwrap();
        light.shadow_depth_bias
    };
    let usual = DirectionalLight::DEFAULT_SHADOW_DEPTH_BIAS;
    assert_eq!((bias(key), bias(other)), (WIDE_BIAS, usual));
}
