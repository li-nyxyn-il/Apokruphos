//! Stylized 128×128 terrain texture arrays for [`super::surface::PixelBase`].
//!
//! Each texture slug in `data/render/terrain_textures.ron` occupies one layer
//! of three `texture_2d_array` GPU textures:
//! - albedo (`Rgba8UnormSrgb`)
//! - OpenGL `+Y` normal (`Rgba8Unorm`)
//! - greyscale roughness (`R8Unorm`)
//!
//! All three repeat and come with mipmaps, filtered along the view too: ground
//! a pixel covers many texels of is their average, and does not flicker as the
//! view moves. Close up, `surface.wesl` keeps the texels' edges sharp.
//!
//! Displacement maps (`*_disp_128.png`) stay as source art on disk and are not
//! embedded or bound at runtime.

use bevy::asset::RenderAssetUsages;
use bevy::image::{
    CompressedImageFormats, Image, ImageAddressMode, ImageFilterMode, ImageSampler,
    ImageSamplerDescriptor, ImageType,
};
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use varif_core::{
    parse_terrain_textures, BiomeTable, SurfaceKind, TerrainTextures, TERRAIN_TEXTURE_SIDE,
};

/// Maximum number of texture layers supported by `PixelBaseUniform::tile_sizes`.
pub const MAX_TEXTURE_SLOTS: usize = 64;

/// Number of `Vec4` rows in `PixelBaseUniform::tile_sizes`.
pub const TILE_SIZE_ROWS: usize = MAX_TEXTURE_SLOTS / 4;

/// The terrain texture mapping file, built in so desktop and web read the same data.
pub const TERRAIN_TEXTURES_RON: &str =
    include_str!("../../../../../data/render/terrain_textures.ron");

/// How many samples along the view a texture seen edge on may take. Ground seen
/// from eye height is squeezed about tenfold 15 m off. PLACEHOLDER.
const ANISOTROPY: u16 = 8;

type EmbeddedTexture = (&'static str, &'static [u8], &'static [u8], &'static [u8]);

/// Embedded `(slug, albedo_png, normal_png, roughness_png)` bytes from `assets/textures/`.
const EMBEDDED_TEXTURES: &[EmbeddedTexture] =
    include!(concat!(env!("OUT_DIR"), "/terrain_textures_embedded.rs"));

/// The parsed built-in [`TerrainTextures`] mapping.
pub fn bundled_terrain_textures() -> TerrainTextures {
    parse_terrain_textures(TERRAIN_TEXTURES_RON).expect("the built-in terrain_textures.ron reads")
}

/// GPU texture arrays and per-layer metadata bound to [`super::surface::PixelBase`].
#[derive(Resource, ExtractResource, Clone, Debug)]
#[extract_app(bevy::render::RenderApp)]
pub struct SurfaceTexturesGpu {
    /// `128 × 128 × N` `Rgba8UnormSrgb` albedo array.
    pub albedo: Handle<Image>,
    /// `128 × 128 × N` `Rgba8Unorm` OpenGL `+Y` normal array.
    pub normal: Handle<Image>,
    /// `128 × 128 × N` `R8Unorm` greyscale roughness array.
    pub roughness: Handle<Image>,
    /// Per-layer tile size in metres, packed 4 per `Vec4`.
    pub tile_sizes: [Vec4; TILE_SIZE_ROWS],
    /// World-space macro variation strength (`0..=1`).
    pub macro_strength: f32,
    /// Number of active texture layers (`0` when running in fallback/untextured mode).
    pub layer_count: u32,
}

impl SurfaceTexturesGpu {
    /// Minimal 1×1×2 fallback arrays with `layer_count == 0`, so every surface
    /// falls back cleanly to its flat palette swatch (for headless/test mode or
    /// untextured materials).
    pub fn fallback(images: &mut Assets<Image>) -> Self {
        let albedo = build_array_image(
            1,
            2,
            TextureFormat::Rgba8UnormSrgb,
            &[255; 8],
            repeat_sampler(),
        );
        let normal = build_array_image(
            1,
            2,
            TextureFormat::Rgba8Unorm,
            &[128, 128, 255, 255, 128, 128, 255, 255],
            repeat_sampler(),
        );
        let roughness =
            build_array_image(1, 2, TextureFormat::R8Unorm, &[255, 255], repeat_sampler());
        Self {
            albedo: images.add(albedo),
            normal: images.add(normal),
            roughness: images.add(roughness),
            tile_sizes: [Vec4::splat(3.0); TILE_SIZE_ROWS],
            macro_strength: 0.0,
            layer_count: 0,
        }
    }
}

/// Builds the GPU texture arrays for `mapping` from the embedded PNG bytes and
/// registers them in `images`. Falls back to [`SurfaceTexturesGpu::fallback`]
/// if `mapping.slugs` is empty.
pub fn build_textures_gpu(
    mapping: &TerrainTextures,
    images: &mut Assets<Image>,
) -> SurfaceTexturesGpu {
    if mapping.slugs.is_empty() {
        return SurfaceTexturesGpu::fallback(images);
    }
    assert!(
        mapping.slugs.len() <= MAX_TEXTURE_SLOTS,
        "too many terrain textures ({} > {MAX_TEXTURE_SLOTS})",
        mapping.slugs.len()
    );

    let side = TERRAIN_TEXTURE_SIDE;
    let pixels = (side * side) as usize;
    let layers = mapping.slugs.len();

    // WebGPU requires D2Array textures to have at least 2 layers on some backends;
    // pad a 1-texture pack by duplicating layer 0 while keeping `layer_count` exact.
    let gpu_layers = layers.max(2);
    let mut albedo_data = Vec::with_capacity(pixels * 4 * gpu_layers);
    let mut normal_data = Vec::with_capacity(pixels * 4 * gpu_layers);
    let mut roughness_data = Vec::with_capacity(pixels * gpu_layers);

    for slug in &mapping.slugs {
        let &(_, albedo_png, normal_png, roughness_png) = EMBEDDED_TEXTURES
            .iter()
            .find(|(s, _, _, _)| s == slug)
            .unwrap_or_else(|| panic!("terrain texture slug {slug:?} is not embedded"));

        albedo_data.extend_from_slice(&decode_rgba8(albedo_png, true, side));
        normal_data.extend_from_slice(&decode_rgba8(normal_png, false, side));
        roughness_data.extend_from_slice(&decode_r8(roughness_png, side));
    }

    if layers == 1 {
        let a0 = albedo_data.clone();
        let n0 = normal_data.clone();
        let r0 = roughness_data.clone();
        albedo_data.extend_from_slice(&a0);
        normal_data.extend_from_slice(&n0);
        roughness_data.extend_from_slice(&r0);
    }

    let mut tile_sizes = [Vec4::splat(mapping.defaults.tile_size_m); TILE_SIZE_ROWS];
    for (i, &size) in mapping.tile_sizes_m.iter().enumerate() {
        let slot = &mut tile_sizes[i / 4];
        match i % 4 {
            0 => slot.x = size,
            1 => slot.y = size,
            2 => slot.z = size,
            _ => slot.w = size,
        }
    }

    let albedo = build_array_image(
        side,
        gpu_layers as u32,
        TextureFormat::Rgba8UnormSrgb,
        &albedo_data,
        repeat_sampler(),
    );
    let normal = build_array_image(
        side,
        gpu_layers as u32,
        TextureFormat::Rgba8Unorm,
        &normal_data,
        repeat_sampler(),
    );
    let roughness = build_array_image(
        side,
        gpu_layers as u32,
        TextureFormat::R8Unorm,
        &roughness_data,
        repeat_sampler(),
    );

    SurfaceTexturesGpu {
        albedo: images.add(albedo),
        normal: images.add(normal),
        roughness: images.add(roughness),
        tile_sizes,
        macro_strength: mapping.defaults.macro_strength,
        layer_count: layers as u32,
    }
}

/// Startup system that builds [`SurfaceTexturesGpu`] once from the bundled
/// `terrain_textures.ron` and embedded PNGs.
pub(crate) fn init_textures_gpu(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let mapping = bundled_terrain_textures();
    let gpu = build_textures_gpu(&mapping, &mut images);
    commands.insert_resource(gpu);
}

fn repeat_sampler() -> ImageSampler {
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: ANISOTROPY,
        ..default()
    })
}

/// An array of `layers` square textures of `side`, a power of two, from their
/// full-size texels in `data`, with all their mipmaps.
fn build_array_image(
    side: u32,
    layers: u32,
    format: TextureFormat,
    data: &[u8],
    sampler: ImageSampler,
) -> Image {
    let channels = data.len() / (side * side * layers) as usize;
    let mut image = Image::new_uninit(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = side.ilog2() + 1;
    image.data = Some(with_mips(data, side as usize, channels, format.is_srgb()));
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image.sampler = sampler;
    image
}

/// Every layer of `data` followed by its mipmaps, each texel the average of the
/// four it stands for. Colours (`srgb`) are averaged as light.
fn with_mips(data: &[u8], side: usize, channels: usize, srgb: bool) -> Vec<u8> {
    // Alpha is never a colour.
    let is_colour = |i: usize| srgb && i % channels < 3;
    let mut out = Vec::with_capacity(data.len() * 4 / 3 + data.len() / side);
    for layer in data.chunks_exact(side * side * channels) {
        out.extend_from_slice(layer);
        let mut level: Vec<f32> = layer
            .iter()
            .enumerate()
            .map(|(i, &byte)| {
                let value = f32::from(byte) / 255.0;
                if is_colour(i) {
                    Srgba::gamma_function(value)
                } else {
                    value
                }
            })
            .collect();
        let mut wide = side;
        while wide > 1 {
            let half = wide / 2;
            let at = |x: usize, y: usize, c: usize| level[(y * wide + x) * channels + c];
            let mut next = Vec::with_capacity(half * half * channels);
            for y in 0..half {
                for x in 0..half {
                    for c in 0..channels {
                        let (x, y) = (2 * x, 2 * y);
                        let sum =
                            at(x, y, c) + at(x + 1, y, c) + at(x, y + 1, c) + at(x + 1, y + 1, c);
                        next.push(sum / 4.0);
                    }
                }
            }
            out.extend(next.iter().enumerate().map(|(i, &value)| {
                let value = if is_colour(i) {
                    Srgba::gamma_function_inverse(value)
                } else {
                    value
                };
                (value * 255.0).round() as u8
            }));
            level = next;
            wide = half;
        }
    }
    out
}

fn decode_png(bytes: &[u8], is_srgb: bool, expected_side: u32) -> Image {
    let image = Image::from_buffer(
        bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        is_srgb,
        ImageSampler::default(),
        RenderAssetUsages::MAIN_WORLD,
    )
    .expect("embedded terrain texture PNG decodes");
    assert_eq!(
        image.size(),
        UVec2::splat(expected_side),
        "terrain texture must be {expected_side}x{expected_side}"
    );
    image
}

fn decode_rgba8(bytes: &[u8], is_srgb: bool, expected_side: u32) -> Vec<u8> {
    let image = decode_png(bytes, is_srgb, expected_side);
    let target = if is_srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    let converted = if image.texture_descriptor.format == target {
        image
    } else {
        image
            .convert(target)
            .expect("terrain texture converts to RGBA8")
    };
    converted.data.expect("decoded PNG holds pixel data")
}

fn decode_r8(bytes: &[u8], expected_side: u32) -> Vec<u8> {
    let image = decode_png(bytes, false, expected_side);
    let format = image.texture_descriptor.format;
    let data = image.data.as_ref().expect("decoded PNG holds pixel data");
    let pixels = (expected_side * expected_side) as usize;
    match format {
        TextureFormat::R8Unorm => data.clone(),
        TextureFormat::Rg8Unorm => data.as_chunks::<2>().0.iter().map(|c| c[0]).collect(),
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => {
            data.as_chunks::<4>().0.iter().map(|c| c[0]).collect()
        }
        other => {
            let rgba = image
                .convert(TextureFormat::Rgba8Unorm)
                .unwrap_or_else(|| panic!("roughness format {other:?} converts to RGBA8"));
            let raw = rgba.data.expect("converted roughness holds pixel data");
            let out: Vec<u8> = raw.as_chunks::<4>().0.iter().map(|c| c[0]).collect();
            assert_eq!(out.len(), pixels);
            out
        }
    }
}

/// Fast index-based texture-layer lookup for terrain meshing.
///
/// Every value is 1-based (`0` = untextured flat palette fallback,
/// `1..=255` = GPU texture-array layer `value - 1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerrainTextureLookup {
    /// Biome table index -> 1-based layer index.
    pub biomes: Vec<u8>,
    /// Biome table index -> 1-based slope layer index (`0` = use `biomes[i]`).
    pub biome_slopes: Vec<u8>,
    /// Overlay table index -> 1-based layer index.
    pub overlays: Vec<u8>,
    pub cliff: u8,
    pub road: u8,
    pub bridge: u8,
    pub stairs: u8,
    pub town_ground: u8,
    pub wall: u8,
}

impl TerrainTextureLookup {
    /// Builds a lookup aligned with `table` from `mapping`.
    pub fn new(mapping: &TerrainTextures, table: &BiomeTable) -> Self {
        let one_based = |layer: Option<&usize>| layer.map_or(0, |&i| (i + 1) as u8);
        Self {
            biomes: table
                .biomes
                .iter()
                .map(|b| one_based(mapping.biomes.get(&b.key)))
                .collect(),
            biome_slopes: table
                .biomes
                .iter()
                .map(|b| one_based(mapping.biome_slopes.get(&b.key)))
                .collect(),
            overlays: table
                .overlays
                .iter()
                .map(|o| one_based(mapping.overlays.get(&o.key)))
                .collect(),
            cliff: one_based(mapping.surfaces.get(&SurfaceKind::Cliff)),
            road: one_based(mapping.surfaces.get(&SurfaceKind::Road)),
            bridge: one_based(mapping.surfaces.get(&SurfaceKind::Bridge)),
            stairs: one_based(mapping.surfaces.get(&SurfaceKind::Stairs)),
            town_ground: one_based(mapping.surfaces.get(&SurfaceKind::TownGround)),
            wall: one_based(mapping.surfaces.get(&SurfaceKind::Wall)),
        }
    }

    /// The 1-based texture layer for open ground (`0` if unmapped).
    /// When `steep` is true and no overlay covers the cell, prefers the
    /// biome's slope texture (e.g. `snow_rock_012` for `vin_vonelhyl`).
    pub fn ground(&self, biome: Option<usize>, overlay: Option<usize>, steep: bool) -> u8 {
        if let Some(ov) = overlay.and_then(|i| self.overlays.get(i)).copied() {
            if ov != 0 {
                return ov;
            }
        }
        if let Some(b) = biome {
            if steep {
                if let Some(&slope) = self.biome_slopes.get(b) {
                    if slope != 0 {
                        return slope;
                    }
                }
            }
            if let Some(&layer) = self.biomes.get(b) {
                return layer;
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::palette::Palette;
    use std::collections::BTreeSet;

    #[test]
    fn built_in_textures_build_37_layer_gpu_arrays_with_expected_formats_and_samplers() {
        let mapping = bundled_terrain_textures();
        let mut images = Assets::<Image>::default();
        let gpu = build_textures_gpu(&mapping, &mut images);

        assert_eq!(gpu.layer_count, 37);
        assert!((gpu.macro_strength - 0.08).abs() < 1e-6);
        assert_eq!(
            mapping.tile_sizes_m[mapping.layer_of("withered_grass").unwrap()],
            8.0
        );
        assert_eq!(
            mapping.tile_sizes_m[mapping.layer_of("cliff_side").unwrap()],
            8.0
        );
        assert_eq!(
            mapping.tile_sizes_m[mapping.layer_of("rocky_trail_02").unwrap()],
            3.0
        );

        let albedo = images.get(&gpu.albedo).unwrap();
        assert_eq!(albedo.texture_descriptor.size.width, 128);
        assert_eq!(albedo.texture_descriptor.size.height, 128);
        assert_eq!(albedo.texture_descriptor.size.depth_or_array_layers, 37);
        assert_eq!(albedo.texture_descriptor.mip_level_count, 8);
        assert_eq!(
            albedo.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );
        match &albedo.sampler {
            ImageSampler::Descriptor(desc) => {
                assert_eq!(desc.mag_filter, ImageFilterMode::Linear);
                assert_eq!(desc.min_filter, ImageFilterMode::Linear);
                assert_eq!(desc.mipmap_filter, ImageFilterMode::Linear);
                assert_eq!(desc.anisotropy_clamp, ANISOTROPY);
                assert_eq!(desc.address_mode_u, ImageAddressMode::Repeat);
                assert_eq!(desc.address_mode_v, ImageAddressMode::Repeat);
            }
            other => panic!("expected explicit descriptor sampler, got {other:?}"),
        }

        let normal = images.get(&gpu.normal).unwrap();
        assert_eq!(normal.texture_descriptor.size.depth_or_array_layers, 37);
        assert_eq!(normal.texture_descriptor.mip_level_count, 8);
        assert_eq!(normal.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        match &normal.sampler {
            ImageSampler::Descriptor(desc) => {
                assert_eq!(desc.mag_filter, ImageFilterMode::Linear);
                assert_eq!(desc.min_filter, ImageFilterMode::Linear);
                assert_eq!(desc.mipmap_filter, ImageFilterMode::Linear);
                assert_eq!(desc.anisotropy_clamp, ANISOTROPY);
                assert_eq!(desc.address_mode_u, ImageAddressMode::Repeat);
                assert_eq!(desc.address_mode_v, ImageAddressMode::Repeat);
            }
            other => panic!("expected explicit descriptor sampler, got {other:?}"),
        }

        let roughness = images.get(&gpu.roughness).unwrap();
        assert_eq!(roughness.texture_descriptor.size.depth_or_array_layers, 37);
        assert_eq!(roughness.texture_descriptor.mip_level_count, 8);
        assert_eq!(roughness.texture_descriptor.format, TextureFormat::R8Unorm);
        match &roughness.sampler {
            ImageSampler::Descriptor(desc) => {
                assert_eq!(desc.mag_filter, ImageFilterMode::Linear);
                assert_eq!(desc.min_filter, ImageFilterMode::Linear);
                assert_eq!(desc.mipmap_filter, ImageFilterMode::Linear);
                assert_eq!(desc.anisotropy_clamp, ANISOTROPY);
                assert_eq!(desc.address_mode_u, ImageAddressMode::Repeat);
                assert_eq!(desc.address_mode_v, ImageAddressMode::Repeat);
            }
            other => panic!("expected explicit descriptor sampler, got {other:?}"),
        }
    }

    /// Ground too far off for its texels to be told apart is their average, so
    /// that it does not flicker as the view moves. Each layer comes whole, its
    /// full size first and unchanged.
    #[test]
    fn each_smaller_size_is_the_average_of_the_one_before() {
        // Two layers of 2 x 2: a black and white check, and plain grey.
        let check = [[0, 0, 0, 255], [255; 4], [255; 4], [0, 0, 0, 255]].concat();
        let grey = [[90, 90, 90, 255]; 4].concat();
        let base = [check.clone(), grey.clone()].concat();
        // Half the light of white is 188 in sRGB, and 128 where the numbers are
        // not colours.
        for (srgb, half) in [(true, 188), (false, 128)] {
            let all = with_mips(&base, 2, 4, srgb);
            assert_eq!(all.len(), 2 * 5 * 4);
            assert_eq!(all[..16], check);
            assert_eq!(all[16..20], [half, half, half, 255]);
            assert_eq!(all[20..36], grey);
            assert_eq!(all[36..], [90, 90, 90, 255]);
        }
        assert_eq!(
            with_mips(&[10, 20, 30, 40], 2, 1, false),
            [10, 20, 30, 40, 25]
        );
    }

    /// The swapped withered-grass albedo is the despeckled 4-colour map.
    #[test]
    fn withered_grass_albedo_is_four_palette_v24_colours() {
        let palette = Palette::bundled();
        let &(_, albedo_png, _, _) = EMBEDDED_TEXTURES
            .iter()
            .find(|(slug, _, _, _)| *slug == "withered_grass")
            .expect("withered_grass is embedded");
        let rgba = decode_rgba8(albedo_png, true, TERRAIN_TEXTURE_SIDE);
        let mut unique = BTreeSet::new();
        for px in rgba.as_chunks::<4>().0 {
            let rgb = [px[0], px[1], px[2]];
            assert!(
                palette.swatches.iter().any(|s| s.rgb == rgb),
                "off-palette {rgb:?}"
            );
            unique.insert(rgb);
        }
        assert_eq!(unique.len(), 4, "{unique:?}");
    }

    #[test]
    fn fallback_gpu_textures_have_zero_active_layers() {
        let mut images = Assets::<Image>::default();
        let gpu = SurfaceTexturesGpu::fallback(&mut images);
        assert_eq!(gpu.layer_count, 0);
        assert!(images.get(&gpu.albedo).is_some());
        assert!(images.get(&gpu.normal).is_some());
        assert!(images.get(&gpu.roughness).is_some());
    }
}
