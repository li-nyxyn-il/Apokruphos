//! The materials file (Lighting System Spec B4 and B13).

use varif_core::{parse_materials, Material, MaterialsError, SurfaceKind, MIN_ROUGHNESS};

const FILE: &str = include_str!("../../../data/render/materials.ron");

fn error(from: &str, to: &str) -> MaterialsError {
    assert!(FILE.contains(from), "{from}");
    parse_materials(&FILE.replacen(from, to, 1)).unwrap_err()
}

#[test]
fn every_surface_has_a_finish_and_water_is_the_smoothest() {
    let materials = parse_materials(FILE).unwrap();
    let water = materials.finish(SurfaceKind::Water);
    for kind in SurfaceKind::ALL {
        let finish = materials.finish(kind);
        assert!(finish.roughness >= MIN_ROUGHNESS, "{kind:?}");
        assert!(finish.roughness >= water.roughness, "{kind:?}");
    }
}

#[test]
fn metals_are_metal_and_nothing_else_is() {
    let materials = parse_materials(FILE).unwrap();
    for material in Material::ALL {
        let metal = matches!(material, Material::Steel | Material::WhiteGold);
        let finish = materials.material(material);
        assert_eq!(finish.metallic, f32::from(u8::from(metal)), "{material:?}");
        assert!(finish.roughness >= MIN_ROUGHNESS, "{material:?}");
    }
}

#[test]
fn a_broken_file_is_refused_and_says_why() {
    let water = "\"water\": (roughness: 0.4";
    assert_eq!(
        error(water, "\"water\": (roughness: 0.3").to_string(),
        "water.roughness must be from 0.35 to 1"
    );
    assert_eq!(
        error(water, "\"water\": (roughness: 0.96").to_string(),
        "ground must be rougher than water"
    );
    assert_eq!(
        error("\"prop\"", "\"tree\""),
        MaterialsError::UnknownSurface("tree".to_string())
    );
    assert_eq!(
        error("\"prop\": (", "// \"prop\": ("),
        MaterialsError::MissingSurface(SurfaceKind::Prop)
    );
    assert_eq!(
        error("\"steel\"", "\"iron\""),
        MaterialsError::UnknownMaterial("iron".to_string())
    );
    assert_eq!(
        error("\"wood\": (", "// \"wood\": ("),
        MaterialsError::MissingMaterial(Material::Wood)
    );
    assert_eq!(
        error("\"steel\": (roughness: 0.4", "\"steel\": (roughness: 0.2").to_string(),
        "steel.roughness must be from 0.35 to 1"
    );
    assert_eq!(error("format: 2", "format: 1"), MaterialsError::Format(1));
    assert!(matches!(
        error("metallic: 0.0", "metallic: \"no\""),
        MaterialsError::Parse(_)
    ));
}
