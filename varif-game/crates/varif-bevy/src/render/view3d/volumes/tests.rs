use super::super::clouds::deck;
use super::*;
use varif_core::Visibility;

fn weather(sky: SkyState) -> Weather {
    Weather {
        sky,
        wind_from_deg: 270,
        wind_force: 3,
        visibility: Visibility::Clear,
    }
}

fn compile() -> String {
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
    let id = |n| AssetId::from(bevy::asset::uuid::Uuid::from_u128(n));
    cache.set_shader(id(40), fullscreen);
    let shader = Shader::from_wesl(VOLUMES_SHADER_SOURCE, VOLUMES_SHADER_PATH);
    cache.set_shader(id(41), shader);
    let wgsl = cache.get(0, id(41), &[]);
    wgsl.expect("volumes.wesl compiles through Bevy's WESL cache")
        .to_string()
}

#[test]
fn the_volumes_shader_is_sound() {
    let wgsl = compile();
    assert!(wgsl.contains("fn volumes_fragment"));
    super::super::tests::validate_wgsl(&wgsl);
}

/// Fog lies in foggy weather alone, and the wind blows from where it comes.
#[test]
fn the_weather_gives_the_air_its_breath() {
    for sky in SkyState::ALL {
        let breath = breath(Some(weather(sky)), deck(sky));
        assert_eq!(breath.fog > 0.0, sky == SkyState::Fog, "{sky:?}");
        assert!(breath.wind[0] > 0.0, "a west wind blows east");
        assert!(breath.wind[1].abs() < 1e-3);
        assert!(breath.damp > 0.0 && breath.cloud_base > 0.0);
    }
    assert_eq!(super::breath(None, None), Breath::default());
}

#[test]
fn halves_are_what_the_texture_reads() {
    // From the standard: one, a half, minus two, the greatest, and nothing.
    for (value, bits) in [
        (1.0, 0x3c00),
        (0.5, 0x3800),
        (-2.0, 0xc000),
        (65_504.0, 0x7bff),
        (1e9, 0x7bff),
        (0.0, 0),
        (1e-9, 0),
        (1.0 / 3.0, 0x3555),
    ] {
        assert_eq!(u16::from_le_bytes(half(value)), bits, "{value}");
    }
}

/// The cover is the cloud noise the ground's shadows are cast by.
#[test]
fn the_cover_is_the_shadows() {
    let bytes = cover_of(9, [1_000.0, -2_000.0]);
    assert_eq!(bytes.len(), COVER_SIDE * COVER_SIDE * 2);
    // The texel whose middle is the middle of the cover.
    let middle = COVER_SIDE / 2;
    let i = (middle * COVER_SIDE + middle) * 2;
    let to = |metres: f32| ((metres + COVER_METRES / 2.0) * TERRAIN_TEXELS_PER_METRE) as i32;
    let noise = cloud_noise(IVec2::new(to(1_000.0), to(-2_000.0)), 9);
    assert_eq!(bytes[i..i + 2], half(noise));
}

/// The maps fill their texture, and their heights are kept from the middle's.
#[test]
fn the_maps_fill_their_texture() {
    let air = Air::new(
        WorldCell::new(0, 0),
        &breath(Some(weather(SkyState::Fog)), None),
        &|cell: WorldCell, _| 5_000.0 + cell.x as f32 * 0.01,
    );
    let (shown, bytes) = sheet_of(&air);
    assert_eq!(bytes.len(), SIDE * SIDE * MAP_LAYERS * 8);
    assert!(shown.is_foggy);
    let middle = ((SIDE / 2) * SIDE + SIDE / 2) * 8;
    let first = u16::from_le_bytes([bytes[middle], bytes[middle + 1]]);
    assert!(first & 0x7fff < 0x3c00, "within a metre of its level");
    assert!((shown.grids[0].level - 5_000.0).abs() < 50.0);
}

/// The shader's numbers are this module's.
#[test]
fn the_shader_has_the_same_numbers() {
    let [near, far] = SUMMITS_DEEP;
    for line in [
        format!("const NEAR_SUMMITS: f32 = {near:?};"),
        format!("const FAR_SUMMITS: f32 = {far:?};"),
        format!("const NOISE_SIDE: f32 = {:?};", noise::NOISE_SIDE as f32),
        format!("grids: array<vec4<f32>, {}>", air::GRIDS.len()),
    ] {
        assert!(VOLUMES_SHADER_SOURCE.contains(&line), "{line}");
    }
    // The shift of the view's origin fits a whole number of every block.
    for name in [
        "FOG_BLOCK",
        "FAR_FOG_BLOCK",
        "CLOUD_BLOCK",
        "CLOUD_WISPS",
        "RAIN_BLOCK",
    ] {
        let text = VOLUMES_SHADER_SOURCE
            .split(&format!("const {name}: f32 = "))
            .nth(1);
        let text = text.expect(name).split(';').next().unwrap();
        assert_eq!(NOISE_REPEATS % text.parse::<f64>().unwrap(), 0.0, "{name}");
    }
}
