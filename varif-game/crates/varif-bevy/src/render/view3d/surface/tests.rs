use super::*;
use crate::render::palette::SwatchMode;
use crate::render::view3d::terrain::CHUNK_METRES;

/// Every base colour is its swatch's own ramp (and compatible mode),
/// whatever its flags: noise and the shade step move it along the ramp,
/// and the far shadow, which is the light's business, not at all.
#[test]
fn the_base_colour_stays_on_its_ramp() {
    let palette = Palette::bundled();
    let origin = ChunkCoord::new(0, 0);
    let albedo = |index: usize, at: Vec3, flags: u8| {
        let t = TERRAIN_TEXELS_PER_METRE;
        surface_albedo(&palette, index as u8, at, origin, flags, t)
    };
    let all = SURFACE_FLAG_GROUND_NOISE | SURFACE_FLAG_SHADE_STEP;
    for (index, swatch) in palette.swatches.iter().enumerate() {
        for i in 0..32 {
            let at = Vec3::new(i as f32 * 0.25 + 0.125, 0.0, 2.875);
            for flags in 0..=all {
                let out = &palette.swatches[usize::from(albedo(index, at, flags))];
                assert_eq!(out.ramp, swatch.ramp);
                assert!(!matches!(
                    (out.mode, swatch.mode),
                    (SwatchMode::Day, SwatchMode::Night) | (SwatchMode::Night, SwatchMode::Day)
                ));
            }
            assert_eq!(albedo(index, at, 0), index as u8);
            assert_eq!(
                albedo(index, at, SURFACE_FLAG_SHADE_STEP),
                palette.shift(index as u8, -1)
            );
        }
    }
}

/// The albedo view is a flag in the uniform, and the shader reads it.
#[test]
fn the_albedo_view_sets_its_flag() {
    let lit = PixelBaseUniform::from_lighting(
        &SurfaceLighting::default(),
        ChunkCoord::new(0, 0),
        &SurfaceFinishes::default(),
    );
    assert_eq!(lit.with_debug(LightingDebug::Lit).flags, 0);
    assert_eq!(lit.with_debug(LightingDebug::Albedo).flags, VIEW_ALBEDO);
    let line = format!("const VIEW_ALBEDO: u32 = {VIEW_ALBEDO}u;");
    assert!(SURFACE_SHADER_SOURCE.contains(&line));
}

/// Ground texels and water glints are anchored to world texels: a
/// floating-origin rebase moves none of them.
#[test]
fn world_anchored_texels_survive_floating_origin_shifts() {
    let palette = Palette::bundled();
    let lighting = SurfaceLighting::default();
    let grass = palette.nearest([0x56, 0x59, 0x3B], &[]);
    let origin_a = ChunkCoord::new(100, 200);
    let origin_b = ChunkCoord::new(107, 195);
    let delta = Vec3::new(
        (origin_a.x - origin_b.x) as f32 * CHUNK_METRES,
        0.0,
        (origin_a.y - origin_b.y) as f32 * CHUNK_METRES,
    );
    for i in 0..40 {
        // Sample interior texel centres so f32 addition does not sit on an exact 0.25 m edge.
        let pos_a = Vec3::new(i as f32 * 0.25 - 5.125, 4.125, i as f32 * 0.5 + 1.125);
        let pos_b = pos_a + delta;
        let tex_a = world_texel(pos_a, lighting.texels_per_metre, origin_texels(origin_a));
        let tex_b = world_texel(pos_b, lighting.texels_per_metre, origin_texels(origin_b));
        assert_eq!(tex_a, tex_b, "world texel unchanged across origin rebase");
        let col_a = surface_albedo(
            &palette,
            grass,
            pos_a,
            origin_a,
            SURFACE_FLAG_GROUND_NOISE,
            lighting.texels_per_metre,
        );
        let col_b = surface_albedo(
            &palette,
            grass,
            pos_b,
            origin_b,
            SURFACE_FLAG_GROUND_NOISE,
            lighting.texels_per_metre,
        );
        assert_eq!(col_a, col_b);
    }

    let (river, _) = water_colours(&palette);
    let glints = WaterGlints {
        chance: 128,
        step: 9,
    };
    let eye_a = Vec3::new(0.0, 5.0, 0.0);
    for i in 0..60 {
        let at_a = Vec3::new(i as f32 * 0.25 - 7.125, 0.0, -(i as f32) * 0.5 - 3.125);
        let a = water_albedo(
            &palette,
            (river, river),
            (at_a, 2.0),
            eye_a,
            origin_a,
            &lighting,
            glints,
        );
        let b = water_albedo(
            &palette,
            (river, river),
            (at_a + delta, 2.0),
            eye_a + delta,
            origin_b,
            &lighting,
            glints,
        );
        assert_eq!(a, b, "the glint at {at_a} unchanged across origin rebase");
    }
}

fn water_colours(palette: &Palette) -> (u8, Vec<u8>) {
    let ramp = palette
        .ramps
        .ramps
        .iter()
        .find(|r| r.name == "Water")
        .expect("the Water ramp");
    let river = palette
        .swatches
        .iter()
        .position(|s| s.name == "River Teal")
        .unwrap() as u8;
    (river, ramp.steps.clone())
}

/// Step 61: water glints are single world texels at the top of the
/// Water ramp, so the water stays on its ramp and in palette; they come
/// and go with the step, are many more on the sun's glitter path, and
/// there are none with no chance or beyond the reach.
#[test]
fn water_glints_on_its_ramp_and_most_on_the_glitter_path() {
    let palette = Palette::bundled();
    let (river, steps) = water_colours(&palette);
    let top = *steps.last().unwrap();
    let lighting = SurfaceLighting {
        sun_dir: Vec3::new(0.0, 0.5, -1.0).normalize(),
        ..SurfaceLighting::default()
    };
    let origin = ChunkCoord::new(0, 0);
    let eye = Vec3::new(0.0, 6.0, 0.0);
    let count = |glints: WaterGlints, ahead: f32, step: u32| {
        let mut lit = 0;
        for i in 0..80 {
            for j in 0..20 {
                let at = Vec3::new(
                    i as f32 * 0.25 - 10.0 + 0.125,
                    0.0,
                    -ahead - j as f32 * 0.25,
                );
                let shaded = water_albedo(
                    &palette,
                    (river, river),
                    (at, 2.0),
                    eye,
                    origin,
                    &lighting,
                    WaterGlints { step, ..glints },
                );
                assert!(steps.contains(&shaded), "water stays on its ramp");
                if shaded == top {
                    lit += 1;
                }
            }
        }
        lit
    };
    let glints = WaterGlints { chance: 6, step: 0 };
    let none = WaterGlints { chance: 0, step: 0 };
    // Looking north toward the sun, 6 m up: the glitter path lies
    // ahead about where the reflected ray meets the sun.
    let path = count(glints, 10.0, 3);
    let aside = {
        let side = SurfaceLighting {
            sun_dir: Vec3::new(1.0, 0.5, 0.0).normalize(),
            ..lighting
        };
        let mut lit = 0;
        for i in 0..80 {
            for j in 0..20 {
                let at = Vec3::new(i as f32 * 0.25 - 10.0 + 0.125, 0.0, -10.0 - j as f32 * 0.25);
                if water_albedo(
                    &palette,
                    (river, river),
                    (at, 2.0),
                    eye,
                    origin,
                    &side,
                    WaterGlints { step: 3, ..glints },
                ) == top
                {
                    lit += 1;
                }
            }
        }
        lit
    };
    assert!(path > 3 * aside.max(1), "{path} on the path, {aside} aside");
    assert!(aside > 0, "a few glints off the path");
    assert_eq!(count(none, 10.0, 3), 0, "no chance, no glints");
    assert_eq!(
        count(glints, GLINT_REACH + 1.0, 3),
        count(none, GLINT_REACH + 1.0, 3),
        "none past the reach, where all the water shows the sky"
    );
    // The same step gives the same glints; another step others.
    assert_eq!(count(glints, 10.0, 3), path);
    let glints_at = |step: u32| -> Vec<bool> {
        (0..400)
            .map(|i| {
                let at = Vec3::new(
                    (i % 40) as f32 * 0.25 + 0.125,
                    0.0,
                    -10.0 - (i / 40) as f32 * 0.25,
                );
                water_albedo(
                    &palette,
                    (river, river),
                    (at, 2.0),
                    eye,
                    origin,
                    &lighting,
                    WaterGlints { chance: 64, step },
                ) == top
            })
            .collect()
    };
    assert_eq!(glints_at(5), glints_at(5));
    assert_ne!(glints_at(5), glints_at(6));
}

/// The share of a patch of water `depth` deep, `ahead` of an eye `up` metres
/// over it, that shows the shallow's pale colour.
fn paleness(depth: f32, ahead: f32, up: f32) -> f32 {
    let palette = Palette::bundled();
    let lighting = SurfaceLighting::default();
    let pale = (0..1_600).filter(|i| {
        let (x, z) = ((i % 40) as f32 * 0.25, (i / 40) as f32 * 0.25);
        let at = Vec3::new(x - 4.875, 0.0, -ahead - z + 5.125);
        let (eye, origin) = (Vec3::new(0.0, up, 0.0), ChunkCoord::new(0, 0));
        let none = WaterGlints::default();
        water_albedo(&palette, (1, 2), (at, depth), eye, origin, &lighting, none) == 1
    });
    pale.count() as f32 / 1_600.0
}

/// Seen at a grazing angle the water shows the sky, in the shallow's pale
/// colour. It comes in by degrees: no ring lies on the water round whoever
/// looks at it.
#[test]
fn grazing_water_shows_the_sky_with_no_ring_on_it() {
    assert!(paleness(3.0, 10.0, 30.0) < 0.05);
    let far = paleness(3.0, 120.0, 2.0);
    assert!((far - GRAZING_MOST).abs() < 0.1, "{far}");
    for up in [1.7, 4.0, 12.0] {
        let mut last = paleness(3.0, 2.0, up);
        for ahead in 3..150 {
            let here = paleness(3.0, ahead as f32, up);
            assert!((here - last).abs() < 0.2, "{up} m up, {ahead} m off");
            last = here;
        }
    }
}

/// The deeper the water, the more of its deep colour it shows and the more it
/// hides: nearly nothing of a foot in 20 cm of it, and everything past 1.5 m.
#[test]
fn water_hides_its_bed_the_deeper_it_is() {
    let look = water_look();
    assert!(water_hides(look, 0.2) < 0.1);
    assert!(water_hides(look, 0.7) > 0.2 && water_hides(look, 0.7) < 0.8);
    assert_eq!(water_hides(look, 1.5), 1.0);
    assert!(paleness(0.2, 2.0, 30.0) > paleness(0.8, 2.0, 30.0));
    assert!(paleness(0.8, 2.0, 30.0) > paleness(1.5, 2.0, 30.0));
    let solid = Vec4::new(look.x, look.y, 1.0, 0.0);
    assert_eq!(water_hides(solid, 0.1), 1.0);
}

/// A mix of two grounds shows as much of the second as its share says.
#[test]
fn the_pattern_holds_to_its_share() {
    for sixteenths in 0..=16 {
        let share = sixteenths as f32 / 16.0;
        let second = (0..16)
            .filter(|i| share > bayer(i % 4 - 2, i / 4 - 2))
            .count();
        assert_eq!(second, sixteenths);
    }
}

/// What a vertex packs beside its own ramp and step comes out as it went in, as
/// `surface.wesl` and `dither.wesl` take it apart.
#[test]
fn a_second_ground_packs_beside_the_first() {
    let palette = Palette::bundled();
    for (i, colour) in [0u8, 7, 90, palette.swatches.len() as u8 - 1]
        .into_iter()
        .enumerate()
    {
        let plain = pack_surface_vertex_textured(&palette, colour, SURFACE_ID_GROUND, 1, 3);
        let under = Under {
            colour: 40,
            layer: 63,
            share: i as f32 / 3.0,
        };
        let packed = with_under(plain, &palette, under);
        let x = packed[0].round() as u32;
        assert!(x < 1 << 24, "a float holds it");
        assert_eq!(x & ((1 << UNDER_SHIFT) - 1), plain[0] as u32);
        assert_eq!((x >> UNDER_SHIFT) & 0xff, pack_leaf(&palette, 40) as u32);
        assert_eq!(x >> UNDER_LAYER_SHIFT, 63);
        let step = (packed[1] + 0.01).floor();
        assert_eq!(step, plain[1]);
        assert!(((packed[1] - step) / SHARE_SPAN - under.share).abs() < 1e-5);
        assert_eq!(packed[2..], plain[2..]);
    }
    let ramps = palette.ramps.ramps.len() as u32;
    assert!(ramps < 1 << UNDER_SHIFT, "{ramps} ramps");
    assert!(pack_leaf(&palette, palette.swatches.len() as u8 - 1) < 256.0);
}

/// The shaders' numbers for two grounds and for water are the CPU's.
#[test]
fn the_shaders_have_the_grounds_constants() {
    let dither = include_str!("../dither.wesl");
    let id = crate::render::view3d::id_pass::SURFACE_ID_SHADER_SOURCE;
    use crate::render::view3d::terrain::DEPTH_TOLD;
    for line in [
        format!("const DEPTH_FROM: f32 = {:?};", DEPTH_TOLD.0),
        format!("const DEPTH_SPAN: f32 = {:?};", DEPTH_TOLD.1 - DEPTH_TOLD.0),
        format!("const SHARE_SPAN: f32 = {SHARE_SPAN:?};"),
    ] {
        assert!(dither.contains(&line), "{line}");
    }
    for source in [SURFACE_SHADER_SOURCE, id] {
        for line in [
            format!("const UNDER_SHIFT: u32 = {UNDER_SHIFT}u;"),
            format!("const FLAG_SOLID: u32 = {SURFACE_FLAG_SOLID}u;"),
        ] {
            assert!(source.contains(&line), "{line}");
        }
    }
    for line in [
        format!("const UNDER_LAYER_SHIFT: u32 = {UNDER_LAYER_SHIFT}u;"),
        format!("const FLAG_TINT: u32 = {SURFACE_FLAG_TINT}u;"),
        format!("const FLAG_TINT_UNDER: u32 = {SURFACE_FLAG_TINT_UNDER}u;"),
        format!("const FLAG_STRATA: u32 = {SURFACE_FLAG_STRATA}u;"),
        format!("const GRAZING_MOST: f32 = {GRAZING_MOST:?};"),
        format!(
            "const GRAZING_SIN: vec2<f32> = vec2<f32>({:?}, {:?});",
            GRAZING_SIN.0, GRAZING_SIN.1
        ),
    ] {
        assert!(SURFACE_SHADER_SOURCE.contains(&line), "{line}");
    }
}

/// Close-up textured ground stays uncalmed; past 45 m the blend is 0.65.
#[test]
fn distance_calm_is_off_close_up_and_peaks_past_45m() {
    assert_eq!(distance_calm(0.0), 0.0);
    assert_eq!(distance_calm(CALM_NEAR_M), 0.0);
    assert!((distance_calm(CALM_FAR_M) - CALM_STRENGTH).abs() < 1e-6);
    assert!((distance_calm(80.0) - CALM_STRENGTH).abs() < 1e-6);
    let mid = distance_calm(0.5 * (CALM_NEAR_M + CALM_FAR_M));
    assert!(mid > 0.0 && mid < CALM_STRENGTH, "{mid}");
    let src = SURFACE_SHADER_SOURCE;
    for (name, value) in [
        ("CALM_NEAR_M", CALM_NEAR_M),
        ("CALM_FAR_M", CALM_FAR_M),
        ("CALM_STRENGTH", CALM_STRENGTH),
    ] {
        let line = format!("const {name}: f32 = ");
        let at = src.find(&line).expect(name) + line.len();
        let text = &src[at..];
        let shader: f32 = text[..text.find(';').unwrap()].parse().unwrap();
        assert_eq!(shader, value, "{name}");
    }
    assert!(src.contains("smoothstep(CALM_NEAR_M, CALM_FAR_M, dist) * CALM_STRENGTH"));
    assert!(src.contains("mix(sampled_normal_ts, vec3<f32>(0.0, 0.0, 1.0), calm)"));
}

/// The ground's textures are read by how much of them a canvas pixel covers.
/// Read at their full size at every distance, they flicker as the view moves.
#[test]
fn the_shader_reads_the_ground_through_its_mipmaps() {
    let src = SURFACE_SHADER_SOURCE;
    for kind in ["albedo", "normal", "roughness"] {
        let call = format!("textureSampleGrad({kind}_textures, {kind}_sampler, ");
        assert!(src.contains(&call), "{kind}");
    }
    assert!(!src.contains("textureSampleLevel("));
}

/// The shader's water constants are the CPU's.
#[test]
fn the_shader_has_the_water_constants() {
    let src = SURFACE_SHADER_SOURCE;
    assert!(src.contains(&format!("const WATER_ID: u32 = {SURFACE_ID_WATER}u;")));
    assert!(src.contains(&format!("const GLITTER_BOOST: u32 = {GLITTER_BOOST}u;")));
    for (name, value) in [("GLINT_REACH", GLINT_REACH), ("GLITTER_COS", GLITTER_COS)] {
        let line = format!("const {name}: f32 = ");
        let at = src.find(&line).expect(name) + line.len();
        let text = &src[at..];
        let shader: f32 = text[..text.find(';').unwrap()].parse().unwrap();
        assert_eq!(shader, value, "{name}");
    }
}

/// The shader finds each surface's finish in the row the CPU puts it in.
#[test]
fn the_shader_has_the_finish_rows() {
    let src = SURFACE_SHADER_SOURCE;
    let row = |kind: SurfaceKind| SurfaceKind::ALL.iter().position(|k| *k == kind).unwrap();
    assert!(src.contains(&format!("array<vec4<f32>, {FINISH_ROWS}>")));
    // Terrain IDs 1 to 8 are the first rows; the skirt is cliff.
    for id in SURFACE_ID_GROUND..=SURFACE_ID_WATER {
        assert_eq!(row(surface_kind(id)), usize::from(id) - 1, "{id}");
    }
    assert_eq!(surface_kind(SURFACE_ID_SKIRT), SurfaceKind::Cliff);
    for (name, id, kind) in [
        ("OBJECT", SURFACE_ID_OBJECT_BASE, SurfaceKind::Character),
        ("BUILDING", SURFACE_ID_BUILDING_BASE, SurfaceKind::Building),
        ("PROP", SURFACE_ID_PROP_BASE, SurfaceKind::Prop),
    ] {
        assert_eq!(surface_kind(id), kind);
        assert_eq!(surface_kind(u16::MAX), SurfaceKind::Prop);
        for line in [
            format!("const {name}_BASE: u32 = {id}u;"),
            format!("const {name}_ROW: u32 = {}u;", row(kind)),
        ] {
            assert!(src.contains(&line), "{line}");
        }
    }
    let uniform = PixelBaseUniform::from_lighting(
        &SurfaceLighting::default(),
        ChunkCoord::new(0, 0),
        &SurfaceFinishes::default(),
    );
    let water = uniform.finishes[row(SurfaceKind::Water)];
    let ground = uniform.finishes[row(SurfaceKind::Ground)];
    assert!(water.x < ground.x && water.z > ground.z, "{water} {ground}");
}

/// Two parts of one object, with one surface ID, take the light by what each
/// is made of, and nothing else in the vertex changes.
#[test]
fn a_material_decides_the_finish_whatever_the_object_is() {
    let src = SURFACE_SHADER_SOURCE;
    for line in [
        format!("const MATERIAL_ROW: u32 = {KIND_ROWS}u;"),
        format!("const MATERIAL_COUNT: u32 = {}u;", Material::ALL.len()),
        format!("min(raw_w >> {MATERIAL_SHIFT}u, MATERIAL_COUNT)"),
    ] {
        assert!(src.contains(&line), "{line}");
    }
    let palette = Palette::bundled();
    let swatch = palette.swatch("White Gold");
    let plain = pack_surface_vertex_textured(&palette, swatch, SURFACE_ID_OBJECT_BASE, 7, 32);
    let finishes = SurfaceFinishes::default();
    let uniform = PixelBaseUniform::from_lighting(
        &SurfaceLighting::default(),
        ChunkCoord::new(0, 0),
        &finishes,
    );
    for material in Material::ALL {
        let packed = with_material(plain, material);
        assert_eq!(packed[..3], plain[..3]);
        let raw_w = packed[3] as u32;
        assert_eq!(raw_w & 0xffff, plain[3] as u32);
        let row = uniform.finishes[KIND_ROWS + (raw_w >> MATERIAL_SHIFT) as usize - 1];
        let finish = finishes.0.material(material);
        assert_eq!(
            row.truncate().to_array(),
            [finish.roughness, finish.metallic, finish.reflectance],
            "{material:?}"
        );
    }
}

#[test]
fn the_shader_has_the_own_look_flag() {
    let flag = format!("const FLAG_OWN_LOOK: u32 = {SURFACE_FLAG_OWN_LOOK}u;");
    assert!(SURFACE_SHADER_SOURCE.contains(&flag));
}

#[test]
fn the_ramp_texture_is_the_palettes() {
    let palette = Palette::bundled();
    let mut images = Assets::<Image>::default();
    let gpu = build_palette_gpu(&palette, &mut images);

    let ramps = images.get(&gpu.ramps).unwrap();
    assert_eq!(ramps.size(), UVec2::new(5, 34));
    assert_eq!(
        ramps.texture_descriptor.format,
        TextureFormat::Rgba8UnormSrgb
    );
}

/// The shader builds against the parts of Bevy's PBR it calls, stubbed
/// here, and passes naga's checks as the GPU would have it.
#[test]
fn surface_shader_validates() {
    use bevy::shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal, ShaderImport};

    let mut cache: ShaderCache<String, ()> = ShaderCache::new((), |_, source, _| match source {
        ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
        ShaderCacheSource::SpirV(_) => Ok(String::new()),
    });
    let id = |n: u128| AssetId::from(bevy::asset::uuid::Uuid::from_u128(n));
    for (n, name, source) in [
        (
            1,
            "forward_io",
            "struct VertexOutput { @builtin(position) position: vec4<f32>, @location(0) world_position: vec4<f32>, @location(1) world_normal: vec3<f32>, @location(5) color: vec4<f32>, @if(VERTEX_UVS_A) @location(2) uv: vec2<f32>, @if(VERTEX_UVS_B) @location(3) uv_b: vec2<f32>, }
             struct FragmentOutput { @location(0) color: vec4<f32>, }",
        ),
        (
            2,
            "pbr_types",
            "struct StandardMaterial { base_color: vec4<f32>, reflectance: vec3<f32>, perceptual_roughness: f32, metallic: f32, }
             struct PbrInput { material: StandardMaterial, N: vec3<f32>, V: vec3<f32>, directional_shadow_factor: f32, }",
        ),
        (
            3,
            "pbr_fragment",
            "import bevy_pbr::render::forward_io::VertexOutput;
             import bevy_pbr::render::pbr_types::{PbrInput, StandardMaterial};
             fn pbr_input_from_standard_material(in: VertexOutput, is_front: bool) -> PbrInput { return PbrInput(StandardMaterial(in.color, vec3<f32>(0.5), 0.5, 0.0), in.world_normal, in.world_normal, 1.0); }",
        ),
        (
            6,
            "pbr_lighting",
            "fn F_AB(perceptual_roughness: f32, NdotV: f32) -> vec2<f32> { return vec2<f32>(perceptual_roughness, NdotV); }
             fn EnvBRDFApprox(F0: vec3<f32>, F_ab: vec2<f32>) -> vec3<f32> { return F0 * F_ab.x + F_ab.y; }",
        ),
        (
            4,
            "pbr_functions",
            "import bevy_pbr::render::pbr_types::PbrInput;
             fn apply_pbr_lighting(in: PbrInput) -> vec4<f32> { return in.material.base_color * in.directional_shadow_factor * in.material.perceptual_roughness * in.material.metallic * in.material.reflectance.x + vec4<f32>(in.N, 0.0); }
             fn main_pass_post_lighting_processing(in: PbrInput, c: vec4<f32>) -> vec4<f32> { return c; }",
        ),
    ] {
        let mut stub = Shader::from_wesl(source, format!("bevy_pbr/render/{name}.wesl"));
        stub.import_path = ShaderImport::Custom(format!("bevy_pbr::render::{name}"));
        cache.set_shader(id(n), stub);
    }
    cache.set_shader(
        id(5),
        Shader::from_wesl(SURFACE_SHADER_SOURCE, SURFACE_SHADER_PATH),
    );
    // The near ground and the models carry colours alone, the far terrain its
    // woods and its shadows too.
    let near = [
        ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), 3),
        ShaderDefVal::Bool("VERTEX_COLORS".into(), true),
    ];
    let far = ["VERTEX_UVS_A", "VERTEX_UVS_B"].map(|def| ShaderDefVal::Bool(def.into(), true));
    let far = [&near[..], &far].concat();
    for (pipeline, defs) in [(0, &near[..]), (1, &far)] {
        let wgsl = cache
            .get(pipeline, id(5), defs)
            .expect("surface.wesl compiles through Bevy's WESL cache");
        assert_eq!(wgsl.contains("uv_b"), pipeline == 1);
        super::super::tests::validate_wgsl(&wgsl);
    }
}

#[test]
fn world_uvs_survive_floating_origin_shifts_on_ground_and_cliffs() {
    let origin_a = ChunkCoord::new(100, 200);
    let origin_b = ChunkCoord::new(107, 195);
    let delta = Vec3::new(
        (origin_a.x - origin_b.x) as f32 * CHUNK_METRES,
        0.0,
        (origin_a.y - origin_b.y) as f32 * CHUNK_METRES,
    );
    let fract_diff = |a: Vec2, b: Vec2| {
        let d = (a - b) - (a - b).round();
        d.abs().max_element()
    };
    for normal in [Vec3::Y, Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
        for tile_size in [2.5, 3.0, 6.0, 8.0] {
            let pos_a = Vec3::new(11.3, 4.7, -8.2);
            let pos_b = pos_a + delta;
            let uv_a = world_surface_uv(
                pos_a,
                normal,
                tile_size,
                TERRAIN_TEXELS_PER_METRE,
                origin_texels(origin_a),
            );
            let uv_b = world_surface_uv(
                pos_b,
                normal,
                tile_size,
                TERRAIN_TEXELS_PER_METRE,
                origin_texels(origin_b),
            );
            assert!(
                fract_diff(uv_a, uv_b) < 1e-3,
                "UV shifted on normal {normal} tile {tile_size}: {uv_a} vs {uv_b}"
            );
        }
    }
}

#[test]
fn vertex_packing_roundtrips_flags_and_texture_layer() {
    let palette = Palette::bundled();
    let swatch = palette.swatch("Granite Mid");
    let packed = pack_surface_vertex_textured(&palette, swatch, SURFACE_ID_CLIFF, 7, 32);
    let raw_w = packed[3].round() as u32;
    assert_eq!(raw_w & 0xff, 7);
    assert_eq!(raw_w >> 8, 32);
    let plain = pack_surface_vertex(&palette, swatch, SURFACE_ID_GROUND, 3);
    let plain_w = plain[3].round() as u32;
    assert_eq!(plain_w & 0xff, 3);
    assert_eq!(plain_w >> 8, 0);
}
