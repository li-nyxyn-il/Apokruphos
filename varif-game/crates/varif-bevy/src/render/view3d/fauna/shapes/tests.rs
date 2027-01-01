use super::*;
use bevy::camera::primitives::MeshAabb;
use varif_core::mob::mobs;

/// Every animal has a shape of its own that stands on the ground, sized
/// against the others as in life, whatever the season, and so has the
/// one drawn far off.
#[test]
fn every_animal_stands_on_its_feet_at_its_own_size() {
    let palette = Palette::bundled();
    let size = |mesh: Mesh| {
        let hull = mesh.get_aabb().unwrap();
        (hull.center.y - hull.half_extents.y, hull.half_extents * 2.0)
    };
    let mut long = std::collections::BTreeMap::new();
    for def in mobs().values().filter(|def| def.spirit.is_none()) {
        for season in Season::ALL {
            let shape = shape_of(def, &palette, season).unwrap();
            let (feet, hull) = size(shape.mesh());
            assert!(feet.abs() < 1e-3, "{}: {feet}", def.name);
            let (feet, far) = size(shape.from_afar().mesh());
            assert!(feet.abs() < 1e-3, "{} far off: {feet}", def.name);
            assert!(far.z > hull.z * 0.5 && far.z < hull.z * 1.1, "{}", def.name);
            long.insert(def.id.to_string(), hull.z);
        }
    }
    let order = [
        "white_mammoth",
        "bison",
        "elk",
        "deer",
        "fox",
        "jackalope",
        "rabbit",
        "squirrel",
    ];
    for pair in order.windows(2) {
        assert!(long[pair[0]] > long[pair[1]], "{pair:?}: {long:?}");
    }
}

/// Antlers are shed in spring and full again by autumn.
#[test]
fn antlers_follow_the_season() {
    let palette = Palette::bundled();
    for id in ["jackalope", "deer", "elk"] {
        let def = varif_core::mob(&varif_core::MobId::new(id)).unwrap();
        let high = |season| {
            let mesh = shape_of(def, &palette, season).unwrap().mesh();
            mesh.get_aabb().unwrap().half_extents.y
        };
        assert!(high(Season::Winter) > high(Season::Spring), "{id}");
        assert_eq!(high(Season::Autumn), high(Season::Winter), "{id}");
    }
}
