//! The noise that gives fog and clouds their billows: a block of it that fits
//! against itself on every side, with smaller copies for looking at from afar.

use super::super::surface::hash_u32;

/// Texels along each side of the block.
pub const NOISE_SIDE: u32 = 64;

/// How many sizes of it there are, down to a texel in 8.
pub const NOISE_SIZES: u32 = 4;

/// Bytes in a texel: broad billows, then fine wisps.
pub const NOISE_BYTES: usize = 2;

fn hash([x, y, z]: [i32; 3], salt: u32) -> u32 {
    hash_u32(
        (x as u32).wrapping_mul(0x9e37_79b1)
            ^ (y as u32).wrapping_mul(0x85eb_ca77)
            ^ (z as u32).wrapping_mul(0xc2b2_ae3d)
            ^ salt,
    )
}

/// Round lumps, `cells` to a side: 1 at the middle of one, 0 far from any.
struct Lumps {
    cells: i32,
    middles: Vec<[f32; 3]>,
}

impl Lumps {
    fn new(cells: i32, salt: u32) -> Lumps {
        let middles = (0..cells.pow(3))
            .map(|i| {
                let h = hash([i % cells, i / cells % cells, i / cells / cells], salt);
                [0, 10, 20].map(|bits| ((h >> bits) & 0x3ff) as f32 / 1023.0)
            })
            .collect();
        Lumps { cells, middles }
    }

    /// `p` is 0 to 1 across the block.
    fn at(&self, p: [f32; 3]) -> f32 {
        let n = self.cells;
        let p = p.map(|v| v * n as f32);
        let cell = p.map(|v| v.floor() as i32);
        let mut nearest = 9.0f32;
        for i in 0..27 {
            let c = [
                cell[0] + i % 3 - 1,
                cell[1] + i / 3 % 3 - 1,
                cell[2] + i / 9 - 1,
            ];
            let w = c.map(|v| v.rem_euclid(n));
            let middle = self.middles[(w[2] * n * n + w[1] * n + w[0]) as usize];
            let away: f32 = (0..3)
                .map(|k| (c[k] as f32 + middle[k] - p[k]).powi(2))
                .sum();
            nearest = nearest.min(away);
        }
        1.0 - nearest.sqrt().min(1.0)
    }
}

/// Smooth hills, `cells` to a side, 0 to 1.
fn hills(p: [f32; 3], cells: i32, salt: u32) -> f32 {
    let p = p.map(|v| v * cells as f32);
    let cell = p.map(|v| v.floor() as i32);
    let part: [f32; 3] = std::array::from_fn(|k| {
        let t = p[k] - cell[k] as f32;
        t * t * (3.0 - 2.0 * t)
    });
    (0..8)
        .map(|i| {
            let d = [i & 1, i >> 1 & 1, i >> 2];
            let c: [i32; 3] = std::array::from_fn(|k| (cell[k] + d[k]).rem_euclid(cells));
            let weight: f32 = (0..3)
                .map(|k| if d[k] == 1 { part[k] } else { 1.0 - part[k] })
                .product();
            (hash(c, salt) & 0xffff) as f32 / 65_535.0 * weight
        })
        .sum()
}

/// `values` as bytes, spread about their middle so that nearly all of 0 to 255
/// is used.
fn spread(values: &[f32]) -> Vec<u8> {
    let count = values.len() as f32;
    let mean = values.iter().sum::<f32>() / count;
    let wide = (values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / count).sqrt();
    (values.iter())
        .map(|v| (((v - mean) / (wide * 4.4) + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

/// Every size of the block, the largest first, one after another.
pub fn block() -> Vec<u8> {
    let side = NOISE_SIDE as usize;
    let lumps = [4, 8, 16, 32].map(|n| Lumps::new(n, 0x51a7 + n as u32));
    let (mut broad, mut fine) = (Vec::new(), Vec::new());
    for i in 0..side.pow(3) {
        let p =
            [i % side, i / side % side, i / side / side].map(|v| (v as f32 + 0.5) / side as f32);
        let [a, b, c, d] = [0, 1, 2, 3].map(|k: usize| lumps[k].at(p));
        let rolling = hills(p, 4, 1) * 0.55 + hills(p, 8, 2) * 0.3 + hills(p, 16, 3) * 0.15;
        broad.push(rolling * 0.75 + (a * 0.6 + b * 0.28 + c * 0.12) * 0.75);
        fine.push(b * 0.5 + c * 0.32 + d * 0.18);
    }
    let (broad, fine) = (spread(&broad), spread(&fine));
    let mut size: Vec<[u8; NOISE_BYTES]> = broad.into_iter().zip(fine).map(|t| t.into()).collect();
    let mut bytes: Vec<u8> = size.as_flattened().to_vec();
    let mut wide = side;
    for _ in 1..NOISE_SIZES {
        let half = wide / 2;
        size = (0..half.pow(3))
            .map(|i| {
                let [x, y, z] = [i % half, i / half % half, i / half / half].map(|v| v * 2);
                std::array::from_fn(|k| {
                    let sum: u32 = (0..8)
                        .map(|d| {
                            let at =
                                ((z + (d >> 2)) * wide + y + (d >> 1 & 1)) * wide + x + (d & 1);
                            u32::from(size[at][k])
                        })
                        .sum();
                    ((sum + 4) / 8) as u8
                })
            })
            .collect();
        bytes.extend_from_slice(size.as_flattened());
        wide = half;
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The block has every size of itself, uses its range, and has no seam:
    /// its first and last layers differ no more than two layers within it.
    #[test]
    fn the_block_fits_against_itself() {
        let bytes = block();
        let texels: u32 = (0..NOISE_SIZES).map(|k| (NOISE_SIDE >> k).pow(3)).sum();
        assert_eq!(bytes.len(), texels as usize * NOISE_BYTES);
        let side = NOISE_SIDE as usize;
        let layer = |z: usize, k: usize| {
            let bytes = &bytes;
            (0..side * side).map(move |i| i32::from(bytes[(z * side * side + i) * NOISE_BYTES + k]))
        };
        for k in 0..NOISE_BYTES {
            let apart = |a: usize, b: usize| -> i32 {
                layer(a, k)
                    .zip(layer(b, k))
                    .map(|(a, b)| (a - b).abs())
                    .sum()
            };
            let within = (0..side - 1).map(|z| apart(z, z + 1)).max().unwrap();
            assert!(apart(side - 1, 0) <= within * 11 / 10, "{k}");
            let (low, high) = (layer(9, k).min().unwrap(), layer(9, k).max().unwrap());
            assert!(low < 60 && high > 195, "{k}: {low} to {high}");
        }
    }
}
