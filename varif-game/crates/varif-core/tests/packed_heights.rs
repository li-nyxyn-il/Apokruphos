//! The height map packed for the web build. `build.rs` checks the real map,
//! value for value, whenever it packs it; these check the ground it does not
//! have, and run on wasm32 too, where the game unpacks.

use varif_core::maps::{HeightMap, MapError};
use varif_core::packed_heights::{pack, unpack};

/// A deterministic wobble from 0 to 65535.
fn noise(x: u32, y: u32) -> u16 {
    let mixed =
        (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77)).wrapping_mul(0xC2B2_AE3D);
    (mixed >> 16) as u16
}

#[test]
fn every_kind_of_ground_reads_back_as_it_was() {
    type Ground = fn(u32, u32) -> u16;
    let grounds: [(&str, Ground); 6] = [
        ("open sea", |_, _| 0),
        ("the highest there is", |_, _| u16::MAX),
        ("a smooth slope", |x, y| (x * 37 + y * 91) as u16),
        ("nothing alike", noise),
        ("cliffs from bottom to top", |x, y| {
            if (x / 9 + y / 7) % 2 == 0 {
                0
            } else {
                u16::MAX
            }
        }),
        ("islands in a sea", |x, y| match (x % 40, y % 30) {
            (12..=25, 8..=19) => 400 + noise(x, y) % 50,
            _ => 0,
        }),
    ];
    for (name, ground) in grounds {
        for (width, height) in [(211, 97), (1, 50), (50, 1), (2, 2), (1, 1)] {
            let grey: Vec<u16> = (0..height)
                .flat_map(|y| (0..width).map(move |x| ground(x, y)))
                .collect();
            let packed = pack(width, height, &grey);
            assert!(
                unpack(&packed) == Some((width, height, grey)),
                "{name}, {width} x {height}"
            );
        }
    }
}

#[test]
fn a_packed_map_sits_where_its_sidecar_says_and_a_cut_one_is_refused() {
    let sidecar = "(scale: Some(2), offset: (2400, 2200), sea_level: 100, white_metres: 8000)";
    let grey: Vec<u16> = (0..64 * 48).map(|i| noise(i % 64, i / 64)).collect();
    let packed = pack(64, 48, &grey);
    let map = HeightMap::from_packed(&packed, sidecar).unwrap();
    assert_eq!(map, HeightMap::from_png(&map.to_png(), sidecar).unwrap());
    assert_eq!(
        (map.grid.offset, map.grey(63, 47)),
        ((2400, 2200), noise(63, 47))
    );

    for cut in [0, 7, packed.len() / 2] {
        let error = HeightMap::from_packed(&packed[..cut], sidecar).unwrap_err();
        assert!(matches!(error, MapError::Packed { .. }), "{error}");
    }
}
