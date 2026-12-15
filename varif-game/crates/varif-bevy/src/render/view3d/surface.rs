//! Surface look: GPU palette textures, index-space banded lighting, and
//! world-anchored texels (Pixel Vista roadmap step 46, spec §1.2, §2.2, §3.1,
//! §3.2).
//!
//! Surfaces are drawn with [`SurfaceMaterial`] directly in palette index space:
//! each face carries its unshaded palette ramp, base step, surface material ID
//! and flags in `Mesh::ATTRIBUTE_COLOR`. The fragment shader (`surface.wesl`)
//! shifts along the ramp by a 4-band sun dot product (3 lit bands + shadow) and
//! deterministic world-anchored texel noise (for biome ground), reading the
//! exact swatch from the 5 × 34 ramp texture ([`RampTable::texture`]).
//!
//! The CPU reference functions ([`band_shift`], [`world_texel`],
//! [`texel_noise_shift`], [`shade_surface`]) mirror `surface.wesl` exactly so
//! lighting, texel stability and palette compliance can be tested headless.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::asset::RenderAssetUsages;
use bevy::image::{Image, ImageSampler};
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use std::path::{Path, PathBuf};
use varif_core::{ChunkCoord, CHUNK_SIZE};

use crate::render::palette::{LightMode, Palette, PaletteLut, LUT_TEXTURE_SIDE};

/// Embedded path for the surface fragment shader.
pub const SURFACE_SHADER_PATH: &str = "varif_bevy/view3d/surface.wesl";

/// The surface fragment shader source.
pub const SURFACE_SHADER_SOURCE: &str = include_str!("surface.wesl");

// --- Surface material and object IDs (spec §1.2, §3.4) ----------------------
// 0 = sky / no surface. 1..=255 = terrain materials. 256..=65535 = objects
// (characters, props, buildings, mounts) via `SurfaceObjectId`.

/// Sky or empty canvas pixel: neither LUT-quantised nor outlined.
pub const SURFACE_ID_SKY: u16 = 0;
/// Smooth biome ground (shared across biomes so rolling hills do not draw
/// grid lines along cell-aligned biome boundaries; ridges outline via depth).
pub const SURFACE_ID_GROUND: u16 = 1;
/// Unwalkable cliff or rock ledge face.
pub const SURFACE_ID_CLIFF: u16 = 2;
/// Road surface.
pub const SURFACE_ID_ROAD: u16 = 3;
/// Bridge over water.
pub const SURFACE_ID_BRIDGE: u16 = 4;
/// Stairs.
pub const SURFACE_ID_STAIRS: u16 = 5;
/// Town stamp open ground.
pub const SURFACE_ID_STAMP: u16 = 6;
/// Town stamp blocked wall / building footprint (placeholder until step 63).
pub const SURFACE_ID_WALL: u16 = 7;
/// Water surface.
pub const SURFACE_ID_WATER: u16 = 8;
/// Far-terrain hole skirt.
pub const SURFACE_ID_SKIRT: u16 = 9;
/// First ID reserved for discrete 3D objects (props, buildings, characters).
pub const SURFACE_ID_OBJECT_BASE: u16 = 256;

// --- Per-surface flags packed in vertex colour alpha ------------------------

/// Apply deterministic world-anchored texel noise (biome ground tops).
pub const SURFACE_FLAG_GROUND_NOISE: u8 = 1;
/// Shade one extra ramp step darker (small non-cliff risers and skirts).
pub const SURFACE_FLAG_SHADE_STEP: u8 = 2;
/// In the shadow of the far horizon (step 57): the shadow band, whatever the
/// face's N·L. Baked per far quad from its corners' horizon angles.
pub const SURFACE_FLAG_FAR_SHADOW: u8 = 4;

/// World-anchored terrain texel density (texels per metre). 4 t/m = 0.25 m
/// texels, dividing `CHUNK_METRES = 64 m` evenly (256 texels per chunk).
/// PLACEHOLDER: tuned at P0 (step 50).
pub const TERRAIN_TEXELS_PER_METRE: f32 = 4.0;

/// Texels along one chunk edge at [`TERRAIN_TEXELS_PER_METRE`].
pub const CHUNK_TEXELS: i32 = CHUNK_SIZE * 2 * (TERRAIN_TEXELS_PER_METRE as i32);

/// Placeholder direction toward the sun (from south-west and high), until step
/// 58's core `sun_at`.
pub const PLACEHOLDER_SUN_DIR: Vec3 = Vec3::new(-0.398_942_3, 0.797_884_6, 0.448_810_1);

/// N·L cutoffs splitting surface lighting into 3 lit bands plus a shadow band
/// (spec §1.2): `> x` = +1, `> y` = 0, `> z` = -1, else -2. PLACEHOLDER.
pub const DEFAULT_BAND_THRESHOLDS: Vec3 = Vec3::new(0.82, 0.45, 0.12);

/// Number of entries in the 1D palette swatch and metadata lookup textures.
pub const SWATCH_TABLE_WIDTH: u32 = 256;

/// Optional per-entity object/material ID written into the ID target
/// (`PixelVistaTargets.id`, `R16Uint`). When present and non-zero, it overrides
/// per-vertex material IDs so characters, props and buildings each carry a
/// distinct silhouette ID (spec §3.4).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceObjectId(pub u16);

/// Active lighting state for the 3D surface pass and LUT post-process.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct SurfaceLighting {
    /// Active palette mode, selecting which 64³ LUT runs in the surface pass.
    pub mode: LightMode,
    /// Normalised world-space direction toward the sun.
    pub sun_dir: Vec3,
    /// N·L cutoffs for the 4 lighting bands (+1, 0, -1, -2).
    pub band_thresholds: Vec3,
    /// Terrain world-anchored texel density (texels per metre).
    pub texels_per_metre: f32,
}

impl Default for SurfaceLighting {
    fn default() -> Self {
        Self {
            mode: LightMode::Day,
            sun_dir: PLACEHOLDER_SUN_DIR.normalize(),
            band_thresholds: DEFAULT_BAND_THRESHOLDS,
            texels_per_metre: TERRAIN_TEXELS_PER_METRE,
        }
    }
}

/// GPU-ready palette textures built once from `Palette::bundled()` (step 42).
#[derive(Resource, ExtractResource, Clone, Debug)]
#[extract_app(bevy::render::RenderApp)]
pub struct SurfacePaletteGpu {
    /// 5 × 34 `Rgba8UnormSrgb` ramp table (`RampTable::texture`), alpha = step count.
    pub ramps: Handle<Image>,
    /// 256 × 1 `Rgba8UnormSrgb` table of exact swatch RGBs by palette index.
    pub swatches: Handle<Image>,
    /// 256 × 1 `R8Uint` table mapping each palette index `i` to `palette.shift(i, -2)`
    /// for near (< 200 m) outlines (spec §3.4).
    pub outline_shifts: Handle<Image>,
    /// Four 512 × 512 `R8Uint` 64³ OKLab LUTs, indexed by [`light_mode_index`].
    pub luts: [Handle<Image>; 4],
    /// Palette index of `"Near Mass"` (haze step 0, used for 200 m–1.5 km outlines).
    pub haze_near_index: u8,
    /// Palette index of `"Mid Ridge"` (haze step 1, used for 1.5 km–5 km outlines).
    pub haze_far_index: u8,
    /// Palette index of `"Void Ink"` (index 0, core mode, clear RGB for `ID == 0`).
    pub sky_index: u8,
}

impl SurfacePaletteGpu {
    /// Returns the 512 × 512 `R8Uint` LUT handle for `mode`.
    pub fn lut_for(&self, mode: LightMode) -> &Handle<Image> {
        &self.luts[light_mode_index(mode)]
    }
}

/// Index of `mode` into [`SurfacePaletteGpu::luts`].
pub const fn light_mode_index(mode: LightMode) -> usize {
    match mode {
        LightMode::Day => 0,
        LightMode::Golden => 1,
        LightMode::Overcast => 2,
        LightMode::Night => 3,
    }
}

/// Builds the GPU textures for `palette` (ramps, swatches, outline shifts, and
/// all four light-mode OKLab LUTs) and registers them in `images`.
pub fn build_palette_gpu(palette: &Palette, images: &mut Assets<Image>) -> SurfacePaletteGpu {
    let (ramp_w, ramp_h, ramp_bytes) = palette.ramps.texture(palette);
    let ramps = images.add(nearest_image(
        ramp_w,
        ramp_h,
        TextureFormat::Rgba8UnormSrgb,
        ramp_bytes,
    ));

    let swatches = images.add(nearest_image(
        SWATCH_TABLE_WIDTH,
        1,
        TextureFormat::Rgba8UnormSrgb,
        swatch_table_bytes(palette),
    ));

    let outline_shifts = images.add(nearest_image(
        SWATCH_TABLE_WIDTH,
        1,
        TextureFormat::R8Uint,
        outline_shift_bytes(palette),
    ));

    let day_lut = PaletteLut::bake(palette, LightMode::Day);
    let day_tex = images.add(nearest_image(
        LUT_TEXTURE_SIDE as u32,
        LUT_TEXTURE_SIDE as u32,
        TextureFormat::R8Uint,
        day_lut.texture(),
    ));
    // Golden and Overcast currently draw on the same core+day swatches as Day
    // (step 42 assumption); separate handles stay ready if a later palette splits them.
    let golden_tex = day_tex.clone();
    let overcast_tex = day_tex.clone();
    let night_lut = PaletteLut::bake(palette, LightMode::Night);
    let night_tex = images.add(nearest_image(
        LUT_TEXTURE_SIDE as u32,
        LUT_TEXTURE_SIDE as u32,
        TextureFormat::R8Uint,
        night_lut.texture(),
    ));

    let named = |name: &str| {
        palette
            .swatches
            .iter()
            .position(|swatch| swatch.name == name)
            .unwrap_or_else(|| panic!("palette has no colour named {name}")) as u8
    };

    SurfacePaletteGpu {
        ramps,
        swatches,
        outline_shifts,
        luts: [day_tex, golden_tex, overcast_tex, night_tex],
        haze_near_index: named("Near Mass"),
        haze_far_index: named("Mid Ridge"),
        sky_index: named("Void Ink"),
    }
}

/// 256 × 1 RGBA8 sRGB bytes for the swatch lookup table (entries past
/// `palette.swatches.len()` repeat swatch 0, `"Void Ink"`).
pub fn swatch_table_bytes(palette: &Palette) -> Vec<u8> {
    let fallback = palette.swatches[0].rgb;
    let mut bytes = Vec::with_capacity(SWATCH_TABLE_WIDTH as usize * 4);
    for i in 0..SWATCH_TABLE_WIDTH as usize {
        let [r, g, b] = palette.swatches.get(i).map_or(fallback, |s| s.rgb);
        bytes.extend_from_slice(&[r, g, b, 255]);
    }
    bytes
}

/// 256 × 1 R8Uint bytes mapping each palette index `i` to `palette.shift(i, -2)`.
pub fn outline_shift_bytes(palette: &Palette) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(SWATCH_TABLE_WIDTH as usize);
    for i in 0..SWATCH_TABLE_WIDTH as usize {
        let shifted = if i < palette.swatches.len() {
            palette.shift(i as u8, -2)
        } else {
            0
        };
        bytes.push(shifted);
    }
    bytes
}

fn nearest_image(width: u32, height: u32, format: TextureFormat, data: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// Uniform block bound to [`SurfaceMaterial`]. Layout matches `SurfaceUniform`
/// in `surface.wesl` (80 bytes, 16-byte aligned).
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct SurfaceUniform {
    pub sun_dir: Vec4,
    pub band_thresholds: Vec4,
    pub origin_texels: IVec2,
    pub texels_per_metre: f32,
    pub flags: u32,
    /// x: a water texel's glint chance in 256 a step; y: the glint step.
    pub glint: UVec4,
    /// xyz: the camera, in the view's floating-origin metres.
    pub eye: Vec4,
}

impl SurfaceUniform {
    pub fn from_lighting(lighting: &SurfaceLighting, origin: ChunkCoord) -> Self {
        Self {
            sun_dir: lighting.sun_dir.normalize_or_zero().extend(0.0),
            band_thresholds: lighting.band_thresholds.extend(0.0),
            origin_texels: origin_texels(origin),
            texels_per_metre: lighting.texels_per_metre,
            flags: 0,
            glint: UVec4::ZERO,
            eye: Vec4::ZERO,
        }
    }

    /// This uniform with the water's `glints`, seen from `eye`.
    pub fn with_water(self, glints: WaterGlints, eye: Vec3) -> Self {
        Self {
            glint: UVec4::new(glints.chance, glints.step, 0, 0),
            eye: eye.extend(1.0),
            ..self
        }
    }
}

// --- Water (step 61, spec §4.2) ------------------------------------------------

/// Where the eye's ray meets water closer to the surface than this sine
/// (about 11.5°), the water shows the sky: one step lighter. PLACEHOLDER.
pub const GRAZING_SIN: f32 = 0.2;
/// How far from the eye water glints, in metres: about where a 0.25 m texel
/// shrinks below one canvas pixel at the 60° view. PLACEHOLDER.
pub const GLINT_REACH: f32 = 150.0;
/// The sun's glitter path: where the eye's ray, reflected off the water,
/// points within this cosine of the sun. PLACEHOLDER.
pub const GLITTER_COS: f32 = 0.9;
/// How many times likelier a glint is on the glitter path. PLACEHOLDER.
pub const GLITTER_BOOST: u32 = 8;

/// The water's glints this frame: each water texel's chance in 256 to glint
/// at each step, and the step (12 a second). Set by
/// the small-life system (`small_life::update_small_life`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaterGlints {
    pub chance: u32,
    pub step: u32,
}

/// True when water texel `(tx, tz)` glints at `step`, at `chance` in 256,
/// as `water_glint` in `surface.wesl`.
pub fn water_glint(tx: i32, tz: i32, step: u32, chance: u32) -> bool {
    let h = hash_u32(
        (tx as u32).wrapping_mul(0x9e37_79b1)
            ^ (tz as u32).wrapping_mul(0xc2b2_ae3d)
            ^ step.wrapping_mul(0x27d4_eb2f),
    ) & 0xff;
    h < chance
}

/// CPU reference of `surface.wesl` for a water sample seen from `eye`:
/// [`shade_surface`]'s shading, a step lighter at a grazing angle, and the
/// ramp's top step where it glints.
#[allow(clippy::too_many_arguments)]
pub fn shade_water(
    palette: &Palette,
    base_swatch: u8,
    normal: Vec3,
    world_pos: Vec3,
    eye: Vec3,
    origin: ChunkCoord,
    flags: u8,
    lighting: &SurfaceLighting,
    glints: WaterGlints,
) -> u8 {
    let n = normal.normalize_or(Vec3::Y);
    let to_eye = eye - world_pos;
    let dist = to_eye.length();
    let v = to_eye / dist.max(1e-4);
    let grazing = i32::from(v.dot(n) < GRAZING_SIN);
    let shift = surface_shift(normal, world_pos, origin, flags, lighting) + grazing;
    if glints.chance > 0 && dist < GLINT_REACH {
        let sun = lighting.sun_dir.normalize_or(Vec3::Y);
        let chance = if (-v).reflect(n).dot(sun) > GLITTER_COS {
            (glints.chance * GLITTER_BOOST).min(256)
        } else {
            glints.chance
        };
        let [tx, _, tz] = world_texel(world_pos, lighting.texels_per_metre, origin_texels(origin));
        if water_glint(tx, tz, glints.step, chance) {
            return palette.shift(base_swatch, i32::from(u8::MAX));
        }
    }
    palette.shift(base_swatch, shift)
}

/// World-texel offset of `origin`'s top-left corner, using wrapping `i32`
/// arithmetic so floating-origin chunk rebases leave world texels invariant.
pub fn origin_texels(origin: ChunkCoord) -> IVec2 {
    IVec2::new(
        origin.x.wrapping_mul(CHUNK_TEXELS),
        origin.y.wrapping_mul(CHUNK_TEXELS),
    )
}

/// Custom Bevy 3D material for index-space banded lighting and world-anchored
/// texels (spec §1.2, §3.1, §3.2).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct SurfaceMaterial {
    #[uniform(0)]
    pub uniform: SurfaceUniform,
    #[texture(1)]
    pub ramp_texture: Handle<Image>,
}

impl Material for SurfaceMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(format!("embedded://{SURFACE_SHADER_PATH}").into())
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Cliff faces and far-terrain skirts are two-sided.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// Packs `(ramp, base_step, surface_id, flags)` into the `ATTRIBUTE_COLOR`
/// `[f32; 4]` expected by `surface.wesl` and `surface_id.wesl`.
pub fn pack_surface_vertex(
    palette: &Palette,
    swatch_index: u8,
    surface_id: u16,
    flags: u8,
) -> [f32; 4] {
    let swatch = &palette.swatches[usize::from(swatch_index)];
    [
        swatch.ramp as f32,
        swatch.step as f32,
        f32::from(surface_id),
        f32::from(flags),
    ]
}

/// Registers the embedded surface shader in Bevy's `EmbeddedAssetRegistry`.
pub(crate) fn embed_surface_shader(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(SURFACE_SHADER_PATH),
            SURFACE_SHADER_SOURCE.as_bytes(),
        );
}

/// Startup system that builds [`SurfacePaletteGpu`] once from `Palette::bundled()`.
pub(crate) fn init_palette_gpu(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let palette = Palette::bundled();
    let gpu = build_palette_gpu(&palette, &mut images);
    commands.insert_resource(gpu);
}

/// Keeps [`SurfaceMaterial`]'s uniform in sync with [`SurfaceLighting`],
/// [`super::ground::GroundOrigin`], the [`WaterGlints`] and the camera's
/// place. Runs after the camera is placed, so the water sees this frame's eye.
pub(crate) fn sync_surface_uniform(
    lighting: Res<SurfaceLighting>,
    glints: Option<Res<WaterGlints>>,
    camera: Query<&Transform, With<crate::render::camera::WorldCamera>>,
    origin: Option<Res<super::ground::GroundOrigin>>,
    terrain_material: Option<Res<super::ground::TerrainMaterial>>,
    mut materials: ResMut<Assets<SurfaceMaterial>>,
) {
    let Some(terrain_material) = terrain_material else {
        return;
    };
    let origin_coord = origin.map_or(ChunkCoord::new(0, 0), |o| o.0);
    let wanted = SurfaceUniform::from_lighting(&lighting, origin_coord).with_water(
        glints.map_or_else(WaterGlints::default, |g| *g),
        camera.single().map_or(Vec3::ZERO, |t| t.translation),
    );
    if let Some(material) = materials.get(&terrain_material.0) {
        if material.uniform == wanted {
            return;
        }
    }
    if let Some(mut material) = materials.get_mut(&terrain_material.0) {
        material.uniform = wanted;
    }
}

// --- CPU reference functions (bit-identical to surface.wesl) ----------------

/// Deterministic 32-bit mix matching `hash_u32` in `surface.wesl`.
pub fn hash_u32(mut v: u32) -> u32 {
    v = (v ^ (v >> 16)).wrapping_mul(0x7feb_352d);
    v = (v ^ (v >> 15)).wrapping_mul(0x846c_a68b);
    v ^ (v >> 16)
}

/// World-anchored integer texel coordinates matching `surface.wesl`.
pub fn world_texel(world_pos: Vec3, texels_per_metre: f32, origin: IVec2) -> [i32; 3] {
    [
        ((world_pos.x * texels_per_metre).floor() as i32).wrapping_add(origin.x),
        (world_pos.y * texels_per_metre).floor() as i32,
        ((world_pos.z * texels_per_metre).floor() as i32).wrapping_add(origin.y),
    ]
}

/// Deterministic two-octave world-space ground noise shift (`-1`, `0`, or `+1`),
/// matching `texel_noise_shift` in `surface.wesl`.
pub fn texel_noise_shift(tx: i32, ty: i32, tz: i32) -> i32 {
    let fine_seed = (tx as u32).wrapping_mul(0x9e37_79b1)
        ^ (ty as u32).wrapping_mul(0x85eb_ca77)
        ^ (tz as u32).wrapping_mul(0xc2b2_ae3d);
    let coarse_seed = ((tx >> 2) as u32).wrapping_mul(0x27d4_eb2f)
        ^ ((ty >> 2) as u32).wrapping_mul(0x1656_67b1)
        ^ ((tz >> 2) as u32).wrapping_mul(0x9e37_79b9);
    let h_fine = hash_u32(fine_seed) & 0xff;
    let h_coarse = hash_u32(coarse_seed) & 0xff;
    if h_coarse < 36 && h_fine < 150 {
        return -1;
    }
    if h_coarse > 224 && h_fine > 110 {
        return 1;
    }
    if h_fine < 14 {
        return -1;
    }
    if h_fine > 246 {
        return 1;
    }
    0
}

/// Index-space lighting band shift (`+1`, `0`, `-1`, or `-2`) matching
/// `band_shift` in `surface.wesl`.
pub fn band_shift(normal: Vec3, sun_dir: Vec3, thresholds: Vec3) -> i32 {
    let ndotl = normal
        .normalize_or(Vec3::Y)
        .dot(sun_dir.normalize_or(Vec3::Y));
    if ndotl > thresholds.x {
        1
    } else if ndotl > thresholds.y {
        0
    } else if ndotl > thresholds.z {
        -1
    } else {
        -2
    }
}

/// CPU reference of `surface.wesl`: computes the shaded palette index for a
/// surface sample from its unshaded `base_swatch`, face `normal`, `world_pos`,
/// floating `origin`, surface `flags` and `lighting`.
pub fn shade_surface(
    palette: &Palette,
    base_swatch: u8,
    normal: Vec3,
    world_pos: Vec3,
    origin: ChunkCoord,
    flags: u8,
    lighting: &SurfaceLighting,
) -> u8 {
    palette.shift(
        base_swatch,
        surface_shift(normal, world_pos, origin, flags, lighting),
    )
}

/// The ramp steps `surface.wesl` moves a sample by, before any water term:
/// its light band, ground noise and shade step.
fn surface_shift(
    normal: Vec3,
    world_pos: Vec3,
    origin: ChunkCoord,
    flags: u8,
    lighting: &SurfaceLighting,
) -> i32 {
    let band = if flags & SURFACE_FLAG_FAR_SHADOW != 0 {
        -2
    } else {
        band_shift(normal, lighting.sun_dir, lighting.band_thresholds)
    };
    let noise = if flags & SURFACE_FLAG_GROUND_NOISE != 0 {
        let [tx, ty, tz] = world_texel(world_pos, lighting.texels_per_metre, origin_texels(origin));
        texel_noise_shift(tx, ty, tz)
    } else {
        0
    };
    let extra = if flags & SURFACE_FLAG_SHADE_STEP != 0 {
        -1
    } else {
        0
    };
    band + noise + extra
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::terrain::CHUNK_METRES;

    #[test]
    fn lighting_has_three_lit_bands_plus_shadow_and_stays_on_ramp() {
        let palette = Palette::bundled();
        let lighting = SurfaceLighting::default();
        let sun = lighting.sun_dir;
        let t = lighting.band_thresholds;

        let mid_shade_normal = Vec3::new(0.8, 0.5, 0.3);
        assert_eq!(band_shift(sun, sun, t), 1);
        assert_eq!(band_shift(Vec3::Y, sun, t), 0);
        assert_eq!(band_shift(mid_shade_normal, sun, t), -1);
        assert_eq!(band_shift(-sun, sun, t), -2);

        // Shifting every swatch under every band stays in the same ramp and mode.
        for (index, swatch) in palette.swatches.iter().enumerate() {
            for normal in [sun, Vec3::Y, mid_shade_normal, -sun] {
                let shaded = shade_surface(
                    &palette,
                    index as u8,
                    normal,
                    Vec3::new(1.25, 0.0, 2.75),
                    ChunkCoord::new(0, 0),
                    SURFACE_FLAG_GROUND_NOISE,
                    &lighting,
                );
                let out = &palette.swatches[usize::from(shaded)];
                assert_eq!(out.ramp, swatch.ramp);
                assert_eq!(out.mode, swatch.mode);
            }
        }
    }

    /// A far quad in the horizon's shadow takes the shadow band even when
    /// it faces the sun (step 57), as `surface.wesl` does.
    #[test]
    fn the_far_shadow_flag_forces_the_shadow_band() {
        let palette = Palette::bundled();
        let lighting = SurfaceLighting::default();
        let sun = lighting.sun_dir;
        let origin = ChunkCoord::new(0, 0);
        let at = Vec3::new(1.25, 0.0, 2.75);
        for index in 0..palette.swatches.len() {
            let base = index as u8;
            let shadow = shade_surface(&palette, base, -sun, at, origin, 0, &lighting);
            for normal in [sun, Vec3::Y, -sun] {
                assert_eq!(
                    shade_surface(
                        &palette,
                        base,
                        normal,
                        at,
                        origin,
                        SURFACE_FLAG_FAR_SHADOW,
                        &lighting
                    ),
                    shadow
                );
            }
        }
    }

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
            let col_a = shade_surface(
                &palette,
                grass,
                Vec3::Y,
                pos_a,
                origin_a,
                SURFACE_FLAG_GROUND_NOISE,
                &lighting,
            );
            let col_b = shade_surface(
                &palette,
                grass,
                Vec3::Y,
                pos_b,
                origin_b,
                SURFACE_FLAG_GROUND_NOISE,
                &lighting,
            );
            assert_eq!(col_a, col_b);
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
                    let shaded = shade_water(
                        &palette,
                        river,
                        Vec3::Y,
                        at,
                        eye,
                        origin,
                        0,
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
                    let at =
                        Vec3::new(i as f32 * 0.25 - 10.0 + 0.125, 0.0, -10.0 - j as f32 * 0.25);
                    if shade_water(
                        &palette,
                        river,
                        Vec3::Y,
                        at,
                        eye,
                        origin,
                        0,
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
            0,
            "none past the reach"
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
                    shade_water(
                        &palette,
                        river,
                        Vec3::Y,
                        at,
                        eye,
                        origin,
                        0,
                        &lighting,
                        WaterGlints { chance: 64, step },
                    ) == top
                })
                .collect()
        };
        assert_eq!(glints_at(5), glints_at(5));
        assert_ne!(glints_at(5), glints_at(6));
    }

    /// Glints are anchored to world texels: a floating-origin rebase moves
    /// none of them.
    #[test]
    fn water_glints_survive_floating_origin_shifts() {
        let palette = Palette::bundled();
        let (river, _) = water_colours(&palette);
        let lighting = SurfaceLighting::default();
        let glints = WaterGlints {
            chance: 128,
            step: 9,
        };
        let origin_a = ChunkCoord::new(100, 200);
        let origin_b = ChunkCoord::new(103, 198);
        let delta = Vec3::new(
            (origin_a.x - origin_b.x) as f32 * CHUNK_METRES,
            0.0,
            (origin_a.y - origin_b.y) as f32 * CHUNK_METRES,
        );
        let eye_a = Vec3::new(0.0, 5.0, 0.0);
        for i in 0..60 {
            let at_a = Vec3::new(i as f32 * 0.25 - 7.125, 0.0, -(i as f32) * 0.5 - 3.125);
            let a = shade_water(
                &palette,
                river,
                Vec3::Y,
                at_a,
                eye_a,
                origin_a,
                0,
                &lighting,
                glints,
            );
            let b = shade_water(
                &palette,
                river,
                Vec3::Y,
                at_a + delta,
                eye_a + delta,
                origin_b,
                0,
                &lighting,
                glints,
            );
            assert_eq!(a, b);
        }
    }

    /// Seen at a grazing angle the water shows the sky: one step lighter.
    #[test]
    fn grazing_water_shows_the_sky() {
        let palette = Palette::bundled();
        let (river, _) = water_colours(&palette);
        let lighting = SurfaceLighting::default();
        let origin = ChunkCoord::new(0, 0);
        let none = WaterGlints::default();
        let at = Vec3::new(0.125, 0.0, -40.125);
        let plain = shade_surface(&palette, river, Vec3::Y, at, origin, 0, &lighting);
        let steep = shade_water(
            &palette,
            river,
            Vec3::Y,
            at,
            Vec3::new(0.0, 30.0, 0.0),
            origin,
            0,
            &lighting,
            none,
        );
        let grazing = shade_water(
            &palette,
            river,
            Vec3::Y,
            at,
            Vec3::new(0.0, 2.0, 0.0),
            origin,
            0,
            &lighting,
            none,
        );
        assert_eq!(steep, plain);
        assert_eq!(grazing, palette.shift(plain, 1));
    }

    /// The shader's water constants are the CPU's.
    #[test]
    fn the_shader_has_the_water_constants() {
        let src = SURFACE_SHADER_SOURCE;
        assert!(src.contains(&format!("const WATER_ID: u32 = {SURFACE_ID_WATER}u;")));
        assert!(src.contains(&format!("const GLITTER_BOOST: u32 = {GLITTER_BOOST}u;")));
        for (name, value) in [
            ("GRAZING_SIN", GRAZING_SIN),
            ("GLINT_REACH", GLINT_REACH),
            ("GLITTER_COS", GLITTER_COS),
        ] {
            let line = format!("const {name}: f32 = ");
            let at = src.find(&line).expect(name) + line.len();
            let text = &src[at..];
            let shader: f32 = text[..text.find(';').unwrap()].parse().unwrap();
            assert_eq!(shader, value, "{name}");
        }
    }

    #[test]
    fn gpu_palette_textures_match_palette_and_luts() {
        let palette = Palette::bundled();
        let mut images = Assets::<Image>::default();
        let gpu = build_palette_gpu(&palette, &mut images);

        let ramps = images.get(&gpu.ramps).unwrap();
        assert_eq!(ramps.size(), UVec2::new(5, 34));
        assert_eq!(
            ramps.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );

        let swatches = images.get(&gpu.swatches).unwrap();
        assert_eq!(swatches.size(), UVec2::new(SWATCH_TABLE_WIDTH, 1));
        assert_eq!(
            swatches.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );
        let data = swatches.data.as_ref().unwrap();
        for (i, swatch) in palette.swatches.iter().enumerate() {
            assert_eq!(
                &data[i * 4..i * 4 + 4],
                &[swatch.rgb[0], swatch.rgb[1], swatch.rgb[2], 255]
            );
        }

        let shifts = images.get(&gpu.outline_shifts).unwrap();
        assert_eq!(shifts.size(), UVec2::new(SWATCH_TABLE_WIDTH, 1));
        assert_eq!(shifts.texture_descriptor.format, TextureFormat::R8Uint);
        let shift_data = shifts.data.as_ref().unwrap();
        for (i, &shifted) in shift_data.iter().enumerate().take(palette.swatches.len()) {
            assert_eq!(shifted, palette.shift(i as u8, -2));
        }

        for mode in LightMode::ALL {
            let lut_img = images.get(gpu.lut_for(mode)).unwrap();
            assert_eq!(lut_img.size(), UVec2::splat(LUT_TEXTURE_SIDE as u32));
            assert_eq!(lut_img.texture_descriptor.format, TextureFormat::R8Uint);
        }
        assert_eq!(
            palette.swatches[usize::from(gpu.haze_near_index)].name,
            "Near Mass"
        );
        assert_eq!(
            palette.swatches[usize::from(gpu.haze_far_index)].name,
            "Mid Ridge"
        );
        assert_eq!(
            palette.swatches[usize::from(gpu.sky_index)].name,
            "Void Ink"
        );
    }

    #[test]
    fn surface_shader_parses_as_valid_wesl() {
        use bevy::shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal, ShaderImport};

        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => Ok(String::new()),
            });
        let mut forward_io = Shader::from_wesl(
            "struct VertexOutput { @builtin(position) position: vec4<f32>, @location(0) world_position: vec4<f32>, @location(1) world_normal: vec3<f32>, @location(5) color: vec4<f32>, }",
            "bevy_pbr/render/forward_io.wesl",
        );
        forward_io.import_path = ShaderImport::Custom("bevy_pbr::render::forward_io".into());
        let io_id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(1));
        cache.set_shader(io_id, forward_io);

        let shader = Shader::from_wesl(SURFACE_SHADER_SOURCE, SURFACE_SHADER_PATH);
        let id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(2));
        cache.set_shader(id, shader);

        let defs = [
            ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), 3),
            ShaderDefVal::Bool("VERTEX_COLORS".into(), true),
        ];
        let compiled = cache
            .get(0, id, &defs)
            .expect("surface.wesl compiles through Bevy's WESL cache");
        assert!(compiled.contains("fn fragment"));
    }
}
