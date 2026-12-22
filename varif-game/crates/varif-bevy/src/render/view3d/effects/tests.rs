use super::*;
use bevy::camera::{CameraProjection, PerspectiveProjection};

fn compile(entry: &str) -> String {
    use bevy::shader::{Shader, ShaderCache, ShaderCacheSource, ShaderImport};
    let mut cache: ShaderCache<String, ()> = ShaderCache::new((), |_, source, _| match source {
        ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
        ShaderCacheSource::SpirV(_) => Ok(String::new()),
    });
    let mut fullscreen = Shader::from_wesl(
        "struct FullscreenVertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32>, }",
        "bevy_core_pipeline/fullscreen_vertex_shader.wesl",
    );
    fullscreen.import_path =
        ShaderImport::Custom("bevy_core_pipeline::fullscreen_vertex_shader".into());
    cache.set_shader(
        AssetId::from(bevy::asset::uuid::Uuid::from_u128(30)),
        fullscreen,
    );
    let id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(31));
    cache.set_shader(
        id,
        Shader::from_wesl(EFFECTS_SHADER_SOURCE, EFFECTS_SHADER_PATH),
    );
    let wgsl = cache
        .get(0, id, &[])
        .expect("effects.wesl compiles through Bevy's WESL cache")
        .to_string();
    assert!(wgsl.contains(entry), "{entry} is in the shader");
    wgsl
}

#[test]
fn effects_shader_compiles_with_both_entry_points() {
    compile("fn effects_fragment");
    let wgsl = compile("fn composite_fragment");
    // Validate the whole module as naga does for the GPU.
    super::super::tests::validate_wgsl(&wgsl);
}

const W: u32 = 160;
const H: u32 = 90;

/// A camera 2 m up on flat ground at height 0, looking north and a
/// little down, at 60° across `W` pixels, `yaw` degrees east of north.
fn camera(yaw: f32) -> (Mat4, Mat4, PerspectiveProjection) {
    let projection = PerspectiveProjection {
        fov: 2.0 * ((30f32.to_radians().tan() * (H as f32 / W as f32)).atan()),
        aspect_ratio: W as f32 / H as f32,
        ..default()
    };
    let clip_from_view = projection.get_clip_from_view();
    let world_from_view = Transform::from_xyz(0.0, 2.0, 0.0)
        .with_rotation(Quat::from_euler(
            EulerRot::YXZ,
            -yaw.to_radians(),
            -4f32.to_radians(),
            0.0,
        ))
        .to_matrix();
    (clip_from_view, world_from_view, projection)
}

/// The test scene: flat "Grass Mid" ground (id 1) under the sky, a fire
/// 6 m ahead, a fog bank 30 m ahead, and the sun low in front.
fn scene(palette: &Palette, yaw: f32, far_ground: bool) -> (EffectsCpu, CompositeInput) {
    scene_with(palette, yaw, far_ground, |_| {})
}

/// [`scene`] with its frame changed by `edit` first.
fn scene_with(
    palette: &Palette,
    yaw: f32,
    far_ground: bool,
    edit: impl FnOnce(&mut EffectsFrame),
) -> (EffectsCpu, CompositeInput) {
    let (clip_from_view, world_from_view, _) = camera(yaw);
    let mut frame = EffectsFrame {
        sun_dir: Vec3::new(0.2, 0.12, -1.0).normalize(),
        fog: Some((
            Vec3::new(-15.0, -1.0, -50.0),
            Vec3::new(15.0, 4.0, -25.0),
            0.15,
        )),
        fires: vec![(Vec3::new(0.5, 0.0, -6.0), 0.5, 1.4)],
        dome_cell: 60f32.to_radians() / W as f32,
        time_step: 7,
        rows: EffectRows::new(palette, LightMode::Day),
        sun_pos: 1.0,
        stars: Vec::new(),
        haze_bands: HAZE_BANDS,
        smokes: Vec::new(),
        air: 1.0,
        smoke_lean: Vec3::ZERO,
    };
    edit(&mut frame);
    let fx = EffectsCpu::new(
        palette,
        EffectsUniform::new(&frame, clip_from_view.inverse(), world_from_view),
    );
    let grass = palette
        .swatches
        .iter()
        .find(|s| s.name == "Grass Mid")
        .unwrap()
        .rgb;
    let mut input = CompositeInput {
        width: W,
        height: H,
        surface: vec![[0, 0, 0]; (W * H) as usize],
        id: vec![0; (W * H) as usize],
        depth: vec![0.0; (W * H) as usize],
    };
    for y in 0..H {
        for x in 0..W {
            let i = (y * W + x) as usize;
            let ray = fx.pixel_ray(x, y, W, H, 0.0);
            if ray.dir.y >= -1e-4 {
                continue;
            }
            let t = ray.origin.y / -ray.dir.y;
            // The far ground stands 10 km out when asked, else the plain.
            let t = if far_ground { t.max(10_000.0) } else { t };
            let hit = ray.origin + ray.dir * t;
            let view = world_from_view.inverse() * hit.extend(1.0);
            let clip = clip_from_view * view;
            input.surface[i] = grass;
            input.id[i] = 1;
            input.depth[i] = clip.z / clip.w;
        }
    }
    (fx, input)
}

/// Done when (Pixel Vista roadmap step 48): the effect hue check
/// passes, and surfaces stay 100% in palette. Over a frame with sky,
/// sun, a fire and a fog bank on grass: every pixel an effect touched
/// keeps to the hues of what it was blended from (no stray hue), and
/// every pixel no effect touched is its surface's exact palette colour.
/// A stray hue put in by hand fails the check.
#[test]
fn the_effect_hue_check_passes_and_surfaces_stay_in_palette() {
    let palette = Palette::bundled();
    for far_ground in [false, true] {
        let (fx, input) = scene(&palette, 0.0, far_ground);
        let output = fx.composite(&input);
        let rows = fx_rows(&palette);
        let failing = hue_check(&palette, rows, &input, &output);
        assert!(
            failing.is_empty(),
            "{} pixels stray in hue, first at {:?}: {:?}",
            failing.len(),
            failing.first().map(|&i| (i as u32 % W, i as u32 / W)),
            failing.first().map(|&i| output[i])
        );
        let mut clear = 0;
        for (i, pixel) in output.iter().enumerate() {
            if pixel.covered {
                continue;
            }
            assert_ne!(input.id[i], 0, "the sky is always an effect");
            assert_eq!(pixel.rgb, input.surface[i], "untouched surface");
            assert!(palette.swatches.iter().any(|s| s.rgb == pixel.rgb));
            clear += 1;
        }
        let count = |bit: u8| output.iter().filter(|p| p.sources & bit != 0).count();
        assert!(count(source::SKY) > 0, "the sky is drawn");
        assert!(count(source::SUN) > 0, "the sun is drawn");
        assert!(count(source::FIRE) > 0, "the fire is drawn");
        assert!(count(source::HAZE) > 0, "fog or haze is drawn");
        if !far_ground {
            assert!(clear > 0, "some ground is clear of every effect");
        }
    }

    // And the check does catch a stray hue: a saturated green where
    // the fire is.
    let (fx, input) = scene(&palette, 0.0, false);
    let mut output = fx.composite(&input);
    let fire = output
        .iter()
        .position(|p| p.covered && p.sources & source::FIRE != 0)
        .expect("a fire pixel");
    output[fire].rgb = [40, 200, 40];
    let failing = hue_check(&palette, fx_rows(&palette), &input, &output);
    assert_eq!(failing, vec![fire]);
}

fn fx_rows(palette: &Palette) -> EffectRows {
    EffectRows::new(palette, LightMode::Day)
}

/// Step 59: a golden-hour frame with the region's sun colour and the
/// stars out keeps the hue check, with the sun disc in the region's
/// colour and each star one dome cell of a gold step.
#[test]
fn a_golden_hour_with_stars_keeps_the_hue_check() {
    let palette = Palette::bundled();
    let rows = EffectRows::new(&palette, LightMode::Golden).with_sun(&palette, "Sunset Gold");
    let sun_pos = rows.sun_pos(&palette);
    let up = |az: f32, el: f32| {
        let (az, el) = (az.to_radians(), el.to_radians());
        Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos())
    };
    let stars = vec![
        Star {
            dir: up(5.0, 12.0),
            major: true,
        },
        Star {
            dir: up(-8.0, 20.0),
            major: false,
        },
    ];
    let sun = up(10.0, 3.0);
    let (fx, input) = scene_with(&palette, 0.0, true, |frame| {
        frame.rows = rows;
        frame.sun_pos = sun_pos;
        frame.sun_dir = sun;
        frame.stars = stars.clone();
    });
    let output = fx.composite(&input);
    let failing = hue_check(&palette, rows, &input, &output);
    assert!(failing.is_empty(), "{} pixels stray in hue", failing.len());
    // The disc is the region's colour.
    let sunset_gold = palette
        .swatches
        .iter()
        .find(|s| s.name == "Sunset Gold")
        .unwrap()
        .rgb;
    let disc = fx.sky(sun).0;
    let want = Vec3::from_array(sunset_gold.map(srgb_to_linear));
    assert!((disc - want).length() < 1e-5, "{disc} vs {want}");
    // The stars: Star Gold for an Akstada, Ornament Gold for a minor.
    assert_eq!(
        fx.sky(stars[0].dir),
        (fx.ramp_colour(rows.gold, MAJOR_STAR_POS), source::STAR)
    );
    assert_eq!(
        fx.sky(stars[1].dir),
        (fx.ramp_colour(rows.gold, MINOR_STAR_POS), source::STAR)
    );
    // Two dome cells away the sky is plain sky.
    let cell = 60f32.to_radians() / W as f32;
    let beside = up(5.0 + 2.0 * cell.to_degrees(), 12.0);
    assert_eq!(fx.sky(beside).1 & source::STAR, 0);
    // An unknown sun colour keeps the default.
    let plain = EffectRows::new(&palette, LightMode::Golden);
    assert_eq!(plain.with_sun(&palette, "No Such Colour"), plain);
    assert_eq!(plain.sun_pos(&palette), 1.0);
}

/// Torches stand at the town sites nearest the start, never more than
/// the fire slots left, and only within reach.
#[test]
fn torches_stand_at_the_nearest_town_sites() {
    let gen = super::super::ground::tests::slice_ground();
    let stamp = &gen.stamps.stamps[0];
    let (x, y) = *stamp.sites.values().next().unwrap();
    let start = WorldCell::new(stamp.origin.x + x as i32, stamp.origin.y + y as i32);
    let torches = town_torches(&gen, start);
    assert!(!torches.is_empty() && torches.len() <= MAX_TORCHES);
    assert_eq!(torches[0].cell, start);
    assert!(torches.iter().all(|t| t.lift > 0.0));
    let far = WorldCell::new(start.x + 10 * TORCH_REACH, start.y);
    assert!(town_torches(&gen, far).iter().all(|t| {
        let (dx, dy) = (t.cell.x - far.x, t.cell.y - far.y);
        dx * dx + dy * dy <= TORCH_REACH * TORCH_REACH
    }));
}

/// Step 61: a chimney 30 m ahead, its top 1 m up, smoking.
fn chimney_scene(palette: &Palette, lean: Vec3) -> (EffectsCpu, CompositeInput) {
    scene_with(palette, 0.0, false, |frame| {
        frame.fires.clear();
        frame.fog = None;
        frame.smokes = vec![Vec3::new(-1.5, 1.0, -30.0)];
        frame.smoke_lean = lean;
    })
}

/// The canvas pixel `p` lands on.
fn pixel_of(fx: &EffectsCpu, p: Vec3) -> (u32, u32) {
    let u = &fx.uniform;
    let view = u.world_from_view.inverse() * p.extend(1.0);
    let clip = u.view_from_clip.inverse() * view;
    let ndc = clip.truncate() / clip.w;
    (
        ((ndc.x * 0.5 + 0.5) * W as f32) as u32,
        ((0.5 - ndc.y * 0.5) * H as f32) as u32,
    )
}

/// Chimney smoke (step 61) keeps the hue check: it is the haze ramp
/// tinted toward the sun colour, never blooms, and covers some sky
/// above the chimney.
#[test]
fn chimney_smoke_keeps_the_hue_check_and_never_blooms() {
    let palette = Palette::bundled();
    let (fx, input) = chimney_scene(&palette, Vec3::ZERO);
    let output = fx.composite(&input);
    let failing = hue_check(&palette, fx_rows(&palette), &input, &output);
    assert!(failing.is_empty(), "{} pixels stray in hue", failing.len());
    let smoky: Vec<usize> = (0..output.len())
        .filter(|&i| output[i].sources & source::SMOKE != 0)
        .collect();
    assert!(smoky.len() > 10, "the smoke is drawn: {}", smoky.len());
    assert!(output.iter().all(|p| p.sources & source::FIRE == 0));
    for y in 0..H {
        for x in 0..W {
            let ray = fx.pixel_ray(x, y, W, H, input.depth[(y * W + x) as usize]);
            let (smoke, _) = fx.effects_pixel(&ray);
            assert!(smoke.truncate().max_element() <= 1.0, "no HDR, so no bloom");
        }
    }
}

/// The smoke rises from the chimney's top and, in a wind, drifts the
/// way the wind blows; in a calm it stands straight.
#[test]
fn smoke_rises_and_leans_downwind() {
    let palette = Palette::bundled();
    let top = Vec3::new(-1.5, 1.0, -30.0);
    let coverage = |fx: &EffectsCpu, input: &CompositeInput| -> (f32, usize) {
        let (mut sum_x, mut n) = (0.0, 0);
        for y in 0..H {
            for x in 0..W {
                let i = (y * W + x) as usize;
                let ray = fx.pixel_ray(x, y, W, H, input.depth[i]);
                if fx.effects_pixel(&ray).0.w > 0.0 {
                    sum_x += x as f32;
                    n += 1;
                }
            }
        }
        (sum_x / n.max(1) as f32, n)
    };
    let (calm_fx, calm_input) = chimney_scene(&palette, Vec3::ZERO);
    let (calm_x, calm_n) = coverage(&calm_fx, &calm_input);
    assert!(calm_n > 0);
    let (base_x, base_y) = pixel_of(&calm_fx, top);
    assert!(
        (calm_x - base_x as f32).abs() < 3.0,
        "{calm_x} over {base_x}"
    );
    // Nothing below the chimney's top.
    for y in (base_y + 2)..H {
        for x in 0..W {
            let i = (y * W + x) as usize;
            let ray = calm_fx.pixel_ray(x, y, W, H, calm_input.depth[i]);
            assert_eq!(calm_fx.effects_pixel(&ray).0.w, 0.0, "at ({x}, {y})");
        }
    }
    // A wind from the west blows it east, to the right.
    let east = smoke_lean(Some(varif_core::Weather {
        sky: varif_core::SkyState::Clear,
        wind_from_deg: 270,
        wind_force: 5,
        visibility: varif_core::Visibility::Clear,
    }));
    assert!(east.x > 0.5 && east.z.abs() < 1e-5, "{east}");
    let (windy_fx, windy_input) = chimney_scene(&palette, east);
    let (windy_x, _) = coverage(&windy_fx, &windy_input);
    assert!(windy_x > calm_x + 5.0, "{windy_x} east of {calm_x}");
}

/// The puffs move up a cell each 12 fps step, and stand still between.
#[test]
fn the_smoke_moves_in_steps() {
    let palette = Palette::bundled();
    let draw = |step: u32| {
        let (fx, input) = scene_with(&palette, 0.0, false, |frame| {
            frame.fires.clear();
            frame.fog = None;
            frame.smokes = vec![Vec3::new(-1.5, 1.0, -30.0)];
            frame.time_step = step;
        });
        let output = fx.composite(&input);
        output.iter().map(|p| p.rgb).collect::<Vec<_>>()
    };
    assert_eq!(draw(40), draw(40));
    assert_ne!(draw(40), draw(43));
}

/// The shader's star and smoke arrays are as long as the CPU's, and
/// its smoke constants are the CPU's.
#[test]
fn the_shader_holds_every_star_and_smoke() {
    assert!(EFFECTS_SHADER_SOURCE.contains(&format!("array<vec4<f32>, {MAX_STARS}>")));
    assert!(EFFECTS_SHADER_SOURCE.contains(&format!("min(fx.star_count, {MAX_STARS}u)")));
    assert!(EFFECTS_SHADER_SOURCE.contains(&format!("smokes: array<vec4<f32>, {MAX_SMOKES}>")));
    assert!(EFFECTS_SHADER_SOURCE.contains(&format!("min(fx.smoke_count, {MAX_SMOKES}u)")));
    for (name, value) in [
        ("SMOKE_RADIUS", SMOKE_RADIUS),
        ("SMOKE_SPREAD", SMOKE_SPREAD),
        ("SMOKE_GRID", SMOKE_GRID),
        ("SMOKE_RISE_PER_STEP", SMOKE_RISE_PER_STEP),
        ("SMOKE_DENSITY", SMOKE_DENSITY),
        ("SMOKE_COLOUR_POS", SMOKE_COLOUR_POS),
    ] {
        let line = format!("const {name}: f32 = ");
        let at = EFFECTS_SHADER_SOURCE.find(&line).expect(name) + line.len();
        let text = &EFFECTS_SHADER_SOURCE[at..];
        let shader: f32 = text[..text.find(';').unwrap()].parse().unwrap();
        assert_eq!(shader, value, "{name}");
    }
}

#[test]
fn effect_colours_are_blends_of_adjacent_ramp_steps() {
    let palette = Palette::bundled();
    let (fx, _) = scene(&palette, 0.0, false);
    let rows = fx_rows(&palette);
    for row in [rows.sky, rows.haze, rows.gold, rows.torch] {
        let steps = &fx.ramps[row as usize];
        for k in 0..=40 {
            let pos = k as f32 / 40.0;
            let c = fx.ramp_colour(row, pos);
            let x = pos * (steps.len() - 1) as f32;
            let i = (x.floor() as usize).min(steps.len() - 1);
            let j = (i + 1).min(steps.len() - 1);
            // On the segment from step i to step j.
            let along = (c - steps[i]).length() + (steps[j] - c).length();
            assert!((along - (steps[j] - steps[i]).length()).abs() < 1e-4);
        }
        // The ends are exact palette colours.
        for (pos, step) in [(0.0, 0), (1.0, steps.len() - 1)] {
            assert_eq!(fx.ramp_colour(row, pos), steps[step]);
        }
    }
}

#[test]
fn the_sky_is_banded_and_dithered_on_the_dome_not_the_screen() {
    let palette = Palette::bundled();
    let (ahead, _) = scene(&palette, 0.0, false);
    let (turned, _) = scene(&palette, 37.0, false);
    // A dome direction has one colour whichever way the camera turns.
    for (az, el) in [(10.0f32, 3.0f32), (-50.0, 20.0), (120.0, 45.0), (0.0, 80.0)] {
        let (az, el) = (az.to_radians(), el.to_radians());
        let dir = Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos());
        assert_eq!(ahead.sky(dir), turned.sky(dir));
    }
    // Going up the dome, the sky takes only its band colours: 4 a
    // ramp step, the dither choosing between neighbouring bands.
    let mut colours = Vec::new();
    for k in 0..400 {
        let el = (k as f32 / 400.0) * 70f32.to_radians();
        let dir = Vec3::new(-0.7 * el.cos(), el.sin(), -0.7 * el.cos()).normalize();
        colours.push(ahead.sky(dir).0);
    }
    let mut distinct: Vec<[u32; 3]> = colours
        .iter()
        .map(|c| c.to_array().map(f32::to_bits))
        .collect();
    distinct.sort_unstable();
    distinct.dedup();
    let steps = ahead.ramps[fx_rows(&palette).sky as usize].len();
    let levels = SKY_BANDS as usize * (steps - 1) + 1;
    assert!(distinct.len() <= levels, "{} colours", distinct.len());
    assert!(distinct.len() > steps, "banded finer than the ramp");
}

#[test]
fn haze_comes_in_bands_and_only_far_off() {
    let palette = Palette::bundled();
    let (fx, _) = scene(&palette, 0.0, false);
    let grass = Vec3::splat(0.1);
    let dir = Vec3::new(1.0, 0.0, 0.0);
    assert_eq!(fx.haze(grass, 7_999.0, dir), (grass, 0));
    let amounts: Vec<Vec3> = [8_000.0, 20_000.0, 30_000.0, 100_000.0, 300_000.0]
        .iter()
        .map(|&d| fx.haze(grass, d, dir).0)
        .collect();
    assert_eq!(amounts[0], amounts[1], "one band from 8 to 25 km");
    assert_ne!(amounts[1], amounts[2]);
    assert_ne!(amounts[3], amounts[4]);
}

#[test]
fn only_the_fire_blooms_and_the_fog_is_depth_tested() {
    let palette = Palette::bundled();
    let (fx, input) = scene(&palette, 0.0, false);
    let mut hdr = 0;
    for y in 0..H {
        for x in 0..W {
            let i = (y * W + x) as usize;
            let ray = fx.pixel_ray(x, y, W, H, input.depth[i]);
            let (texel, sources) = fx.effects_pixel(&ray);
            if texel.truncate().max_element() > 1.0 {
                assert_ne!(sources & source::FIRE, 0, "only fire is HDR");
                hdr += 1;
            }
            // Ground nearer than the fog bank's front hides it.
            if input.id[i] != 0 && ray.surface < 25.0 && sources & source::FIRE == 0 {
                assert_eq!(texel, Vec4::ZERO, "({x}, {y})");
            }
        }
    }
    assert!(hdr > 0, "the fire's core is bright enough to bloom");
    // Without the fire, nothing blooms.
    let mut frame_fx = fx.uniform;
    frame_fx.fire_count = 0;
    let quiet = EffectsCpu::new(&palette, frame_fx);
    let output = quiet.composite(&input);
    assert!(output.iter().all(|p| p.sources & source::FIRE == 0));
}

/// Unlit air is dark: with the air dimmed for the night, the fog bank is no
/// brighter than that share of its daylight colour.
#[test]
fn the_fog_dims_with_the_air() {
    let palette = Palette::bundled();
    let brightest = |air: f32| {
        let (fx, input) = scene_with(&palette, 0.0, false, |frame| {
            frame.fires.clear();
            frame.air = air;
        });
        (0..W * H)
            .map(|i| {
                let ray = fx.pixel_ray(i % W, i / W, W, H, input.depth[i as usize]);
                fx.effects_pixel(&ray).0.truncate().max_element()
            })
            .fold(0.0, f32::max)
    };
    let day = brightest(1.0);
    assert!(day > 0.1, "{day}");
    assert!((brightest(0.03) - day * 0.03).abs() < 1e-6);
}

#[test]
fn hue_arcs_wrap_round() {
    use std::f64::consts::PI;
    let (start, width) = hue_arc(&[3.0, -3.0]).unwrap();
    assert!((width - (2.0 * PI - 6.0)).abs() < 1e-9);
    assert!((start - 3.0).abs() < 1e-9);
    let (start, width) = hue_arc(&[0.1, 0.5, 0.3]).unwrap();
    assert!((start - 0.1).abs() < 1e-9 && (width - 0.4).abs() < 1e-9);
    assert_eq!(hue_arc(&[]), None);
}
