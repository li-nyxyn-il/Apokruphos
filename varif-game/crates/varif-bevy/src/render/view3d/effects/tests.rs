use super::super::lighting::LightLook;
use super::super::sky_light::haze_bands;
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

fn keys() -> LightingKeys {
    LightingKeys::default()
}

/// The test scene: flat "Grass Mid" ground (id 1) under the sky, a fire
/// 6 m ahead, and the sun low in front.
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
        fires: vec![(Vec3::new(0.5, 0.0, -6.0), 0.5, 1.4)],
        time_step: 7,
        rows: EffectRows::new(palette),
        sun_pos: 1.0,
        haze_bands: HAZE_BANDS,
        haze_amounts: HAZE_AMOUNTS,
        smokes: Vec::new(),
        light: LightingState::clear_day(&keys().0),
        moon: keys().0.moon.ordinary,
        smoke_lean: Vec3::ZERO,
        cloud_tones: [0.4, 0.6, 0.8].map(Vec3::splat),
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
        stars: vec![Vec4::ZERO; (W * H) as usize],
        veil: vec![Vec4::ZERO; (W * H / 4) as usize],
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

/// Over a frame with sky, sun, and a fire on grass, every pixel
/// no effect touched is its surface's exact palette colour.
#[test]
fn surfaces_no_effect_touches_stay_in_the_palette() {
    let palette = Palette::bundled();
    for far_ground in [false, true] {
        let (fx, input) = scene(&palette, 0.0, far_ground);
        let output = fx.composite(&input);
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
        assert!(count(source::HAZE) > 0 || !far_ground, "haze is drawn");
        if !far_ground {
            assert!(clear > 0, "some ground is clear of every effect");
        }
    }
}

/// A direction `az` degrees east of north and `el` up.
fn up(az: f32, el: f32) -> Vec3 {
    let (az, el) = (az.to_radians(), el.to_radians());
    Vec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos())
}

/// A clear night's light, the moon toward `moon`.
fn night(moon: Vec3) -> LightingState {
    let file = keys().0;
    LightingState {
        look: LightLook::of(file.key(varif_core::TimeKey::Night)),
        illuminance: 0.0,
        toward: moon,
        sun_show: 0.0,
        moon_dir: moon,
        moon_show: 1.0,
        star_show: 1.0,
    }
}

/// The sun's disc is far brighter than white, and its corona falls smoothly
/// from it to the open sky, with no steps, in the region's sun colour or the
/// default for a colour the palette hasn't got.
#[test]
fn the_sun_is_brighter_than_white_in_a_smooth_corona() {
    let palette = Palette::bundled();
    let plain = EffectRows::new(&palette);
    let rows = plain.with_sun(&palette, "Sunset Gold");
    let sun = up(10.0, 20.0);
    let draw = |shows: f32| {
        let (fx, _) = scene_with(&palette, 0.0, true, |frame| {
            frame.rows = rows;
            frame.sun_pos = rows.sun_pos(&palette);
            frame.sun_dir = sun;
            frame.light.sun_show = shows;
            // One flat sky, so that all that changes is the sun's.
            frame.light.look.sky_horizon = frame.light.look.sky_zenith;
        });
        fx
    };
    let (fx, hidden) = (draw(1.0), draw(0.0));
    let sky = hidden.sky(sun).0;
    assert_eq!(hidden.sky(sun).1 & source::SUN, 0);
    assert!(fx.sky(sun).0.min_element() > 5.0, "{}", fx.sky(sun).0);

    let added = |away: f32| fx.sky(up(10.0, 20.0 + away)).0 - sky;
    let gold = palette
        .swatches
        .iter()
        .find(|s| s.name == "Sunset Gold")
        .unwrap()
        .rgb;
    let edge = SUN_RADIUS_DEGREES + SUN_LIMB_DEGREES;
    let mut last = added(edge + 0.01);
    assert!(last.max_element() > 1.0);
    assert!(last.normalize().dot(linear(gold).normalize()) > 0.9999);
    // Even steps of a pixel out: each a little darker, none by much.
    for step in 1..=((SUN_GLOW_DEGREES - edge) / 0.1) as u32 {
        let here = added(edge + 0.01 + step as f32 * 0.1);
        let fell = last.max_element() - here.max_element();
        assert!(fell > 0.0 && fell < 0.15, "{step}: {fell}");
        last = here;
    }
    assert!(last.max_element() < 0.001, "it fades out: {last}");
    assert!(added(SUN_GLOW_DEGREES + 0.1).length() < 1e-6);

    assert_eq!(plain.with_sun(&palette, "No Such Colour"), plain);
    assert_eq!(plain.sun_pos(&palette), 1.0);
}

/// A star shows in its own colour over the open sky, and not over a
/// surface, the moon's disc or a cloud, nor where the stars are not out.
#[test]
fn stars_lie_behind_the_moon_the_clouds_and_the_ground() {
    let palette = Palette::bundled();
    let red = linear([0xE8, 0x1F, 0x1F]);
    let moon = up(0.0, 10.0);
    // Every pixel of the target a star, so what hides them shows.
    let drawn = |edit: &dyn Fn(&mut EffectsFrame)| {
        let (fx, mut input) = scene_with(&palette, 0.0, true, |frame| {
            frame.light = night(moon);
            frame.sun_dir = up(200.0, -10.0);
            frame.fires.clear();
            edit(frame);
        });
        input.stars.fill(red.extend(1.0));
        let output = fx.composite(&input);
        (fx, input, output)
    };
    let (fx, input, output) = drawn(&|_| {});
    let (mut open, mut behind) = (0, 0);
    for (i, pixel) in output.iter().enumerate() {
        let (x, y) = (i as u32 % W, i as u32 / W);
        let away = fx.pixel_ray(x, y, W, H, 0.0).dir.angle_between(moon);
        let is_star = pixel.sources & source::STAR != 0;
        if input.id[i] != 0 {
            assert!(!is_star, "over the ground");
        } else if away < MOON_RADIUS_DEGREES.to_radians() * 0.99 {
            assert!(!is_star, "over the moon");
            behind += 1;
        } else if away > MOON_RADIUS_DEGREES.to_radians() * 1.01 {
            assert!(is_star);
            assert_eq!(pixel.rgb, [0xE8, 0x1F, 0x1F]);
            open += 1;
        }
    }
    assert!(open > 1_000 && behind > 3, "{open} {behind}");

    let (_, _, output) = drawn(&|frame| frame.light.star_show = 0.0);
    assert!(output.iter().all(|p| p.sources & source::STAR == 0));

    // Cloud with no gaps hides them all.
    let (fx, mut input, _) = drawn(&|_| {});
    input.veil.fill(air(1.0, 1.0, 3.0, 1.0));
    let output = fx.composite(&input);
    for (i, pixel) in output.iter().enumerate().filter(|(i, _)| input.id[*i] == 0) {
        assert_eq!(pixel.rgb, [linear_to_srgb(0.8); 3], "{i}");
    }
}

/// The moon's lit side faces the sun: all of it when full, half at the
/// quarter, none when new. It steps through its four colours down to the edge
/// of the dark, and the rest is its shadow colour.
#[test]
fn the_moon_shows_its_phase() {
    let palette = Palette::bundled();
    let moon = up(0.0, 20.0);
    let ilys = keys().0.moon.ordinary;
    // How many samples are each lit colour, how many the shadow, and how many
    // of the lit are east.
    let lit = |sun: Vec3| {
        let (fx, _) = scene_with(&palette, 0.0, true, |frame| {
            frame.light = night(moon);
            frame.sun_dir = sun;
        });
        let (mut face, mut shadow, mut east) = ([0u32; 4], 0u32, 0u32);
        for i in -10..=10 {
            for j in -10..=10 {
                let (x, y) = (i as f32 * 0.15, j as f32 * 0.15);
                if x.hypot(y) > 1.65 {
                    continue;
                }
                let at = fx.sky(up(x / 20f32.to_radians().cos(), 20.0 + y)).0;
                let is = |rgb| (at - linear(rgb)).length() < 1e-4;
                match ilys.face.iter().position(|&rgb| is(rgb)) {
                    Some(step) => {
                        face[step] += 1;
                        east += u32::from(i > 0);
                    }
                    None => {
                        assert!(is(ilys.shadow), "{at}");
                        shadow += 1;
                    }
                }
            }
        }
        (face, shadow, east)
    };
    let (face, shadow, _) = lit(-moon);
    let whole: u32 = face.iter().sum();
    assert!(face[0] > whole / 2 && whole > 300, "{face:?}");
    assert_eq!(shadow, 0);
    let (face, _, east) = lit(Vec3::X);
    let half: u32 = face.iter().sum();
    assert!(face.iter().all(|&step| step > 0), "{face:?}");
    assert!(
        (half as f32 / whole as f32 - 0.5).abs() < 0.1,
        "{half} {whole}"
    );
    assert!(east as f32 > 0.9 * half as f32, "lit from the east");
    let (face, shadow, _) = lit(moon);
    assert_eq!((face, shadow), ([0; 4], whole));
}

/// The moon's halo comes from its lit part alone: all round a full moon, on
/// the sunward side of a half or a crescent, and none about a new moon.
#[test]
fn the_moons_halo_follows_its_lit_part() {
    let palette = Palette::bundled();
    let moon = up(0.0, 20.0);
    // The halo just off the disc east, above, west and below it, as shares of
    // the strength it has there about a full moon, the sun `turn` degrees
    // round from the moon toward the east.
    let halo = |turn: f32| {
        let (fx, _) = scene_with(&palette, 0.0, true, |frame| {
            frame.light = night(moon);
            frame.light.look.sky_horizon = frame.light.look.sky_zenith;
            let turn = turn.to_radians();
            frame.sun_dir = moon * turn.cos() + Vec3::X * turn.sin();
        });
        let sky = fx.uniform.sky_zenith.truncate();
        let colour = fx.uniform.moon_halo.truncate();
        let off = MOON_RADIUS_DEGREES + 0.1;
        let fall = 1.0 - 0.1 / (MOON_GLOW_DEGREES - MOON_RADIUS_DEGREES);
        let full = fall * fall * fx.uniform.moon_halo.w;
        let east = off / 20f32.to_radians().cos();
        [(east, 0.0), (0.0, off), (-east, 0.0), (0.0, -off)].map(|(x, y)| {
            let at = fx.sky(up(x, 20.0 + y)).0;
            (at - sky).x / (colour - sky).x / full
        })
    };
    for share in halo(180.0) {
        assert!((share - 1.0).abs() < 0.02, "full: {share}");
    }
    let [east, above, west, below] = halo(90.0);
    assert!(east > 0.95 && west < 0.05, "half: {east} {west}");
    assert!((above - 0.5).abs() < 0.05 && (below - 0.5).abs() < 0.05);
    let [gibbous_east, _, gibbous_west, _] = halo(135.0);
    assert!(gibbous_east > east && gibbous_west > west && gibbous_west < 0.6);
    let [crescent_east, _, crescent_west, _] = halo(45.0);
    assert!(crescent_east < east && crescent_west < 0.03 && crescent_east > 0.3);
    for share in halo(0.0) {
        assert!(share.abs() < 0.01, "new: {share}");
    }
}

/// The Dead Moon is a dark disc that hides the stars, whatever its phase, in
/// a closed rim one pixel wide. The ordinary moon has no rim.
#[test]
fn the_dead_moon_hides_the_stars_in_a_thin_rim() {
    let palette = Palette::bundled();
    let look = keys().0.moon;
    let moon = up(0.0, 10.0);
    let draw = |face, sun| {
        let (fx, mut input) = scene_with(&palette, 0.0, true, |frame| {
            frame.light = night(moon);
            frame.sun_dir = sun;
            frame.moon = face;
            frame.fires.clear();
        });
        input.stars.fill(linear([0xE8, 0x1F, 0x1F]).extend(1.0));
        let output = fx.composite(&input);
        (fx, output)
    };
    let rim = look.dead.rim.unwrap();
    for sun in [up(200.0, -10.0), up(90.0, -10.0), moon] {
        let (fx, output) = draw(look.dead, sun);
        let on = |x: i32, y: i32| {
            let ray = fx.pixel_ray(x as u32, y as u32, W, H, 0.0);
            ray.dir.angle_between(moon) < MOON_RADIUS_DEGREES.to_radians()
        };
        let (mut rims, mut dark) = (0, 0);
        for (i, pixel) in output.iter().enumerate() {
            let (x, y) = (i as i32 % W as i32, i as i32 / W as i32);
            if !on(x, y) {
                assert_ne!(pixel.rgb, rim);
                continue;
            }
            assert_eq!(pixel.sources & source::STAR, 0);
            let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)];
            if beside.iter().all(|(dx, dy)| on(x + dx, y + dy)) {
                assert_eq!(pixel.rgb, look.dead.shadow);
                dark += 1;
            } else {
                assert_eq!(pixel.rgb, rim);
                rims += 1;
            }
        }
        assert!(rims > 8 && dark > 8, "{rims} {dark}");
    }
    let (_, output) = draw(look.ordinary, moon);
    assert!(output.iter().any(|p| p.rgb == look.ordinary.shadow));
    assert!(output.iter().all(|p| p.rgb != rim));
}

/// Step 61: a chimney 30 m ahead, its top 1 m up, smoking.
fn chimney_scene(palette: &Palette, lean: Vec3) -> (EffectsCpu, CompositeInput) {
    scene_with(palette, 0.0, false, |frame| {
        frame.fires.clear();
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

/// Chimney smoke (step 61) never blooms, and covers some sky above the
/// chimney.
#[test]
fn chimney_smoke_never_blooms() {
    let palette = Palette::bundled();
    let (fx, input) = chimney_scene(&palette, Vec3::ZERO);
    let output = fx.composite(&input);
    let smoky: Vec<usize> = (0..output.len())
        .filter(|&i| output[i].sources & source::SMOKE != 0)
        .collect();
    assert!(smoky.len() > 10, "the smoke is drawn: {}", smoky.len());
    assert!(output.iter().all(|p| p.sources & source::FIRE == 0));
    for y in 0..H {
        for x in 0..W {
            let ray = fx.pixel_ray(x, y, W, H, input.depth[(y * W + x) as usize]);
            let (smoke, _) = fx.effects_pixel(&ray, Vec4::ZERO);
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
                if fx.effects_pixel(&ray, Vec4::ZERO).0.w > 0.0 {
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
            assert_eq!(
                calm_fx.effects_pixel(&ray, Vec4::ZERO).0.w,
                0.0,
                "at ({x}, {y})"
            );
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
            frame.smokes = vec![Vec3::new(-1.5, 1.0, -30.0)];
            frame.time_step = step;
        });
        let output = fx.composite(&input);
        output.iter().map(|p| p.rgb).collect::<Vec<_>>()
    };
    assert_eq!(draw(40), draw(40));
    assert_ne!(draw(40), draw(43));
}

/// The shader's smoke array is as long as the CPU's, and its constants are
/// the CPU's.
#[test]
fn the_shader_holds_every_smoke_and_the_cpus_numbers() {
    assert!(EFFECTS_SHADER_SOURCE.contains(&format!("smokes: array<vec4<f32>, {MAX_SMOKES}>")));
    assert!(EFFECTS_SHADER_SOURCE.contains(&format!("min(fx.smoke_count, {MAX_SMOKES}u)")));
    assert!(EFFECTS_SHADER_SOURCE.contains(&format!(
        "const MOON_GLOW_CHORDS: u32 = {MOON_GLOW_CHORDS}u;"
    )));
    for (name, value) in [
        ("SMOKE_RADIUS", SMOKE_RADIUS),
        ("SMOKE_SPREAD", SMOKE_SPREAD),
        ("SMOKE_GRID", SMOKE_GRID),
        ("SMOKE_RISE_PER_STEP", SMOKE_RISE_PER_STEP),
        ("SMOKE_DENSITY", SMOKE_DENSITY),
        ("SMOKE_SHADE", SMOKE_SHADE),
        ("SUN_RADIUS", SUN_RADIUS_DEGREES.to_radians()),
        ("SUN_LIMB", SUN_LIMB_DEGREES.to_radians()),
        ("SUN_BRIGHTNESS", SUN_BRIGHTNESS),
        ("SUN_WHITE", SUN_WHITE),
        ("SUN_GLOW", SUN_GLOW_DEGREES.to_radians()),
        ("SUN_GLOW_STRENGTH", SUN_GLOW_STRENGTH),
        ("SUN_GLOW_FALL", SUN_GLOW_FALL),
        ("MOON_RADIUS", MOON_RADIUS_DEGREES.to_radians()),
        ("MOON_GLOW", MOON_GLOW_DEGREES.to_radians()),
        ("MOON_GLOW_SOFTNESS", MOON_GLOW_SOFTNESS),
        ("MOON_STEP_1", MOON_STEPS[0]),
        ("MOON_STEP_2", MOON_STEPS[1]),
        ("MOON_STEP_3", MOON_STEPS[2]),
        ("VEIL_TONES", VEIL_TONES),
        ("VEIL_BLEND", VEIL_BLEND),
        ("VEIL_NEAR", VEIL_NEAR),
        ("VEIL_SUN_GLOW", VEIL_SUN_GLOW),
        ("HAZE_IS_LOW", HAZE_IS_LOW),
        ("HAZE_HIGH", HAZE_HIGH),
        ("HAZE_HIGH_UP", HAZE_HIGH_UP),
        ("HAZE_HIGHEST", HAZE_HIGHEST),
        ("HAZE_HIGHEST_UP", HAZE_HIGHEST_UP),
        ("HAZE_PLANET", HAZE_PLANET),
    ] {
        let line = format!("const {name}: f32 = ");
        let at = EFFECTS_SHADER_SOURCE.find(&line).expect(name) + line.len();
        let text = &EFFECTS_SHADER_SOURCE[at..];
        let shader: f32 = text[..text.find(';').unwrap()].parse().unwrap();
        assert!((shader - value).abs() < 1e-6, "{name}: {shader} {value}");
    }
}

#[test]
fn effect_colours_are_blends_of_adjacent_ramp_steps() {
    let palette = Palette::bundled();
    let (fx, _) = scene(&palette, 0.0, false);
    let rows = EffectRows::new(&palette);
    for row in [rows.sun, rows.torch] {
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

/// The sky is a smooth gradient up the dome, the same all round it and
/// whichever way the camera turns, so nothing in it can shimmer.
#[test]
fn the_sky_is_smooth_and_fixed_to_the_dome() {
    let palette = Palette::bundled();
    let sunless = |yaw: f32| {
        let (fx, _) = scene_with(&palette, yaw, false, |frame| frame.light.sun_show = 0.0);
        fx
    };
    let (ahead, turned) = (sunless(0.0), sunless(37.0));
    let mut last = ahead.sky(up(0.0, 0.0)).0;
    assert_eq!(last, ahead.uniform.sky_horizon.truncate());
    for k in 1..=700 {
        let el = k as f32 * 0.1;
        let here = ahead.sky(up(0.0, el)).0;
        assert_eq!(here, turned.sky(up(0.0, el)).0);
        assert!((here - ahead.sky(up(120.3, el)).0).length() < 1e-4);
        assert!((here - last).length() < 0.01, "{el}: {last} {here}");
        last = here;
    }
    let zenith = ahead.uniform.sky_zenith.truncate();
    assert!((last - zenith).length() < 1e-6);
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

/// The haze lies low: a peak of 12 km seen from 111 km off stands out at least
/// twice as much from the air as the plain at its foot, and as much as it did
/// before where it is no higher than the eye. A short view still ends in haze.
#[test]
fn a_great_peak_stands_out_of_the_haze() {
    let palette = Palette::bundled();
    let (mut fx, _) = scene(&palette, 0.0, false);
    let rock = Vec3::splat(0.1);
    let far = 111_000.0_f32;
    let fall = far * far / (2.0 * HAZE_PLANET);
    let toward = |up: f32| Vec3::new(-far, up - fall, 0.0);
    let left = |up: f32| {
        let way = toward(up);
        let (away, dir) = (way.length(), way.normalize());
        let (a, _) = fx.haze(rock, away, dir);
        let (b, _) = fx.haze(rock * 2.0, away, dir);
        (b - a).length() / rock.length()
    };
    let (foot, top) = (left(0.0), left(11_000.0));
    assert!(
        top >= 2.0 * foot - 1e-4,
        "{top} at the top, {foot} at the foot"
    );
    let mut last = 0.0;
    for up in (0..=12).map(|km| km as f32 * 1_000.0) {
        let eff = 1.0 - fx.haze_distance(toward(up).length(), toward(up).normalize()) / far;
        assert!(eff >= last - 1e-3, "{up}");
        last = eff;
    }
    assert!((fx.haze_distance(50.0, Vec3::NEG_Y) - 50.0).abs() < 1e-3);
    (fx.uniform.haze_bands, fx.uniform.haze_amounts) = {
        let (bands, amounts) = haze_to(HAZE_BANDS, 6);
        (bands.into(), amounts.into())
    };
    let (dir, edge) = (Vec3::new(0.8, 0.6, 0.0), fx.uniform.haze_bands.w);
    assert_eq!(fx.haze_distance(edge, dir), edge);
}

/// Only the fire is bright enough to bloom, and the ground hides what is
/// behind it.
#[test]
fn only_the_fire_blooms() {
    let palette = Palette::bundled();
    let (fx, input) = scene(&palette, 0.0, false);
    let mut hdr = 0;
    for y in 0..H {
        for x in 0..W {
            let i = (y * W + x) as usize;
            let ray = fx.pixel_ray(x, y, W, H, input.depth[i]);
            let (texel, sources) = fx.effects_pixel(&ray, Vec4::ZERO);
            if texel.truncate().max_element() > 1.0 {
                assert_ne!(sources & source::FIRE, 0, "only fire is HDR");
                hdr += 1;
            }
            if input.id[i] != 0 && ray.surface < 5.0 {
                assert_eq!(texel, Vec4::ZERO, "({x}, {y})");
            }
        }
    }
    assert!(hdr > 0, "the fire's core is bright enough to bloom");
}

/// A texel of the VEIL target: how lit the air is, how much it covers, how
/// many kilometres off it is, and how much of it is cloud.
fn air(light: f32, cover: f32, kilometres: f32, cloud: f32) -> Vec4 {
    Vec4::new(light * cover, cover, kilometres * cover, cloud * cover)
}

/// At night the fog is no brighter than the night key's near-black, with none
/// of the sun's colour in it.
#[test]
fn the_fog_is_dark_at_night() {
    let palette = Palette::bundled();
    let seen = |light: LightingState| {
        let (fx, _) = scene_with(&palette, 0.0, false, |frame| frame.light = light);
        let sunward = fx.uniform.sun_dir.truncate();
        let lit = air(1.0, 0.9, 0.05, 0.0);
        fx.veil_over(Vec3::ZERO, lit, sunward).0.max_element()
    };
    assert!(seen(LightingState::clear_day(&keys().0)) > 0.1);
    let night = night(Vec3::Y);
    let dark = seen(night);
    assert!(dark > 0.0 && dark <= 1.2 * night.look.fog.max_element());
}

/// The air is shaded in a few tones, each a run of light, with a blend between
/// two of them and no jump.
#[test]
fn the_air_is_shaded_in_a_few_tones() {
    let tones: Vec<f32> = (0..=1_000)
        .map(|i| EffectsCpu::in_tones(i as f32 / 1_000.0))
        .collect();
    assert!(tones.is_sorted() && tones[0] == 0.0 && tones[1_000] == 1.0);
    let flat = tones.windows(2).filter(|w| w[0] == w[1]).count();
    assert!(flat > 500, "{flat}");
    let steepest = tones.windows(2).map(|w| w[1] - w[0]).fold(0.0, f32::max);
    assert!(steepest < 0.02, "{steepest}");
}

/// Fog behind a near thing stays behind it, though the two share a texel of
/// air, and the fire in front of the fog is hardly dimmed.
#[test]
fn a_near_edge_keeps_the_fog_behind_it() {
    let palette = Palette::bundled();
    let (fx, mut input) = scene(&palette, 0.0, false);
    // A post two metres off, three pixels wide, before the sky.
    let near = {
        let (clip_from_view, _, _) = camera(0.0);
        let clip = clip_from_view * Vec4::new(0.0, 0.0, -2.0, 1.0);
        clip.z / clip.w
    };
    let is_post = |x: u32| (80..83).contains(&x);
    for i in (0..W * 30).filter(|i| is_post(i % W)) {
        input.id[i as usize] = 1;
        input.depth[i as usize] = near;
    }
    // Every texel that saw past the post has thick fog 400 m off in it.
    for i in 0..input.veil.len() as u32 {
        let (x, y) = (i % (W / 2), i / (W / 2));
        if !(is_post(x * 2 + 1) && y * 2 + 1 < 30) {
            input.veil[i as usize] = air(1.0, 0.9, 0.4, 0.0);
        }
    }
    for i in 2 * W..28 * W {
        let (x, y) = (i % W, i / W);
        let surface = fx.pixel_ray(x, y, W, H, input.depth[i as usize]).surface;
        let veil = fx.veil_at(&input, x, y, surface);
        if is_post(x) {
            assert!(veil.y < 0.02, "({x}, {y}): {veil}");
        } else if input.id[i as usize] == 0 {
            assert!(veil.y > 0.85, "({x}, {y}): {veil}");
        }
    }
    let fire = |veil| {
        let texels = (0..W * H).map(|i| {
            let ray = fx.pixel_ray(i % W, i / W, W, H, input.depth[i as usize]);
            fx.effects_pixel(&ray, veil).0.w
        });
        texels.fold(0.0, f32::max)
    };
    let open = fire(Vec4::ZERO);
    assert!(fire(air(1.0, 0.9, 0.4, 0.0)) > 0.98 * open);
    assert!(fire(air(1.0, 0.9, 0.002, 0.0)) < 0.2 * open);
}

/// Cloud before the sky hides it, and is in the clouds' own colours, by how
/// much light reaches it; far off it goes into the haze.
#[test]
fn clouds_take_their_colours_from_their_light() {
    let palette = Palette::bundled();
    let (fx, _) = scene_with(&palette, 0.0, false, |frame| frame.light.sun_show = 0.0);
    let seen = |light, kilometres| {
        let veil = air(light, 1.0, kilometres, 1.0);
        fx.veil_over(Vec3::X, veil, Vec3::Z).0
    };
    for (light, tone) in [(0.0, 0.4), (0.5, 0.6), (1.0, 0.8)] {
        assert!((seen(light, 2.0) - Vec3::splat(tone)).length() < 1e-5);
    }
    let horizon = fx.uniform.sky_horizon.truncate();
    let off = |kilometres| (seen(0.0, kilometres) - horizon).length();
    assert!(off(300.0) < off(60.0) && off(60.0) < off(2.0));
}

/// With all the far terrain drawn the haze is the weather's own. Drawn less
/// far, it comes in so that the last ground is the colour of the sky behind
/// it, in clear weather and in fog.
#[test]
fn a_short_render_distance_ends_in_haze() {
    let palette = Palette::bundled();
    let away_from_the_sun = Vec3::Z;
    let ground = Vec3::new(0.1, 0.3, 0.05);
    for visibility in [varif_core::Visibility::Clear, varif_core::Visibility::Fog] {
        let bands = haze_bands(visibility);
        for open in OPEN_LEVELS..=super::super::far::FAR_LEVELS {
            assert_eq!(haze_to(bands, open), (bands, HAZE_AMOUNTS));
        }
        for levels in 1..OPEN_LEVELS {
            let (fx, _) = scene_with(&palette, 0.0, true, |frame| {
                (frame.haze_bands, frame.haze_amounts) = haze_to(bands, levels);
            });
            let bands = fx.uniform.haze_bands.to_array();
            assert!(bands.is_sorted(), "{levels}: {bands:?}");
            let edge = level_reach(levels);
            let (seen, _) = fx.haze(ground, 0.95 * edge, away_from_the_sun);
            let horizon = fx.uniform.sky_horizon.truncate();
            assert!((seen - horizon).length() < 1e-5, "{visibility:?}, {levels}");
            let near = fx.haze(ground, 100.0, away_from_the_sun).0;
            assert_eq!(near, ground, "{levels}: clear close by");
        }
    }
}
