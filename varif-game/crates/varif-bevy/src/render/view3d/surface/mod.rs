//! The pixel base: GPU palette textures and world-anchored texels under
//! Bevy's lighting (Lighting System Spec B1; Pixel Vista spec §2.2, §3.2).
//!
//! Surfaces are drawn with [`SurfaceMaterial`]: Bevy's `StandardMaterial`
//! extended by [`PixelBase`]. Each face carries its palette ramp, base step,
//! surface material ID and flags in `Mesh::ATTRIBUTE_COLOR`. The fragment
//! shader (`surface.wesl`) moves along the ramp by deterministic
//! world-anchored texel noise (for biome ground), reads the exact swatch from
//! the 5 × 34 ramp texture (`RampTable::texture`) and gives it to Bevy's PBR
//! lighting as the base colour. The lit result is not put back on the
//! palette.
//!
//! The CPU reference functions ([`world_texel`], [`texel_noise_shift`],
//! [`surface_albedo`], [`water_albedo`]) mirror `surface.wesl` and `dither.wesl` exactly so
//! texel stability and palette compliance can be tested headless.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::image::{Image, ImageSampler};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use std::path::{Path, PathBuf};
use varif_core::{
    parse_materials, ChunkCoord, Finish, Material, Materials, SurfaceKind, WaterAppearance,
    CHUNK_SIZE, MIN_ROUGHNESS,
};

use super::clouds::Clouds;
use super::far::FarTerrain;
use super::ground::GroundOrigin;
use super::lighting::{LightingDebug, LightingState};
use super::terrain::Under;
use super::terrain_textures::{SurfaceTexturesGpu, TILE_SIZE_ROWS};
use super::woods::painted_from;
use crate::render::palette::{LightMode, Palette};
use crate::settings::Settings;
use crate::wading::bundled_transitions;

/// Embedded path for the surface fragment shader.
pub const SURFACE_SHADER_PATH: &str = "varif_bevy/view3d/surface.wesl";

/// The surface fragment shader source.
pub const SURFACE_SHADER_SOURCE: &str = concat!(
    include_str!("../surface.wesl"),
    include_str!("../dither.wesl")
);

// --- Surface material and object IDs (spec §1.2, §3.4) ----------------------
// 0 = sky / no surface. 1..=255 = terrain materials. 256..=65535 = objects
// via `SurfaceObjectId`: 256..1024 for the party and tokens, and from
// `SURFACE_ID_BUILDING_BASE` up for town buildings, so no building shares
// the party's ID. The last 512 are for plants and boulders.

/// Sky or empty canvas pixel.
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
/// First ID reserved for discrete 3D objects (props, buildings, characters),
/// which are the surfaces that get outlines.
pub const SURFACE_ID_OBJECT_BASE: u16 = 256;
/// First ID for town buildings, above the block for the party and tokens.
pub const SURFACE_ID_BUILDING_BASE: u16 = 1024;
/// First ID for standing props ([`super::plants`]), above the 64,000 for
/// buildings and up to the last ID there is.
pub const SURFACE_ID_PROP_BASE: u16 = SURFACE_ID_BUILDING_BASE + 64_000;

// --- Per-surface flags packed in vertex colour alpha ------------------------

/// Apply deterministic world-anchored texel noise (biome ground tops).
pub const SURFACE_FLAG_GROUND_NOISE: u8 = 1;
/// Shade one extra ramp step darker (small non-cliff risers and skirts).
pub const SURFACE_FLAG_SHADE_STEP: u8 = 2;
/// A model made in Blender ([`super::models`]): its colours, finish and glow
/// are its own textures'.
pub const SURFACE_FLAG_OWN_LOOK: u8 = 8;
/// The texture is turned to the surface's own palette colour, and gives only
/// its light and dark.
pub const SURFACE_FLAG_TINT: u8 = 4;
/// The same for the ground under it ([`super::terrain::Under`]).
pub const SURFACE_FLAG_TINT_UNDER: u8 = 16;
/// Bare rock: how much of the ground under it shows goes by the height, in
/// level strata, and not by its share.
pub const SURFACE_FLAG_STRATA: u8 = 32;
/// Water that hides what is under it whatever its depth: the far terrain's, which
/// has no bed.
pub const SURFACE_FLAG_SOLID: u8 = 64;

/// World-anchored terrain texel density (texels per metre). 4 t/m = 0.25 m
/// texels, dividing `CHUNK_METRES = 64 m` evenly (256 texels per chunk).
/// PLACEHOLDER: tuned at P0 (step 50).
pub const TERRAIN_TEXELS_PER_METRE: f32 = 4.0;

/// Texels along one chunk edge at [`TERRAIN_TEXELS_PER_METRE`].
pub const CHUNK_TEXELS: i32 = CHUNK_SIZE * 2 * (TERRAIN_TEXELS_PER_METRE as i32);

/// Placeholder direction toward the sun (from south-west and high), until step
/// 58's core `sun_at`.
pub const PLACEHOLDER_SUN_DIR: Vec3 = Vec3::new(-0.398_942_3, 0.797_884_6, 0.448_810_1);

/// Optional per-entity object/material ID written into the ID target
/// (`PixelVistaTargets.id`, `R16Uint`). When present and non-zero, it overrides
/// per-vertex material IDs so characters, props and buildings each carry a
/// distinct silhouette ID (spec §3.4).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceObjectId(pub u16);

/// Active lighting state for the 3D surfaces.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct SurfaceLighting {
    /// The time of day and weather, for the water's glints. The light itself is
    /// [`super::lighting::LightingState`].
    pub mode: LightMode,
    /// Normalised world-space direction toward the sun, or the moon.
    pub sun_dir: Vec3,
    /// Terrain world-anchored texel density (texels per metre).
    pub texels_per_metre: f32,
}

impl Default for SurfaceLighting {
    fn default() -> Self {
        Self {
            mode: LightMode::Day,
            sun_dir: PLACEHOLDER_SUN_DIR.normalize(),
            texels_per_metre: TERRAIN_TEXELS_PER_METRE,
        }
    }
}

/// The palette on the GPU, built once from `Palette::bundled()` (step 42).
#[derive(Resource, ExtractResource, Clone, Debug)]
#[extract_app(bevy::render::RenderApp)]
pub struct SurfacePaletteGpu {
    /// 5 × 34 `Rgba8UnormSrgb` ramp table (`RampTable::texture`), alpha = step count.
    pub ramps: Handle<Image>,
}

/// Builds the GPU texture for `palette`'s ramps and registers it in `images`.
pub fn build_palette_gpu(palette: &Palette, images: &mut Assets<Image>) -> SurfacePaletteGpu {
    let (ramp_w, ramp_h, ramp_bytes) = palette.ramps.texture(palette);
    SurfacePaletteGpu {
        ramps: images.add(nearest_image(
            ramp_w,
            ramp_h,
            TextureFormat::Rgba8UnormSrgb,
            ramp_bytes,
        )),
    }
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

/// The materials file, built in so the browser has it too.
const MATERIALS_RON: &str = include_str!("../../../../../../data/render/materials.ron");

/// How each kind of surface takes the light: the materials file, or what the
/// dev menu has made of it.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct SurfaceFinishes(pub Materials);

impl Default for SurfaceFinishes {
    fn default() -> Self {
        SurfaceFinishes(parse_materials(MATERIALS_RON).expect("the built-in materials file reads"))
    }
}

/// How many kinds of surface have a finish.
pub const KIND_ROWS: usize = SurfaceKind::ALL.len();

/// How many rows [`PixelBaseUniform::finishes`] has: the kinds of surface,
/// then the materials.
pub const FINISH_ROWS: usize = KIND_ROWS + Material::ALL.len();

/// Where a vertex's material is in its packed flags: above the 8 bits of
/// flags and the 8 of texture layer. 0 is none, and the kind of surface
/// decides the finish. The packed number is an `f32` blended across the
/// triangle, so it is kept well under the 24 bits one holds exactly.
pub const MATERIAL_SHIFT: u32 = 16;

/// The kind of surface a vertex's surface ID stands for, as `finish_row` in
/// `surface.wesl`, whose rows are [`SurfaceKind::ALL`]'s places.
pub fn surface_kind(surface_id: u16) -> SurfaceKind {
    match surface_id {
        SURFACE_ID_CLIFF | SURFACE_ID_SKIRT => SurfaceKind::Cliff,
        SURFACE_ID_ROAD => SurfaceKind::Road,
        SURFACE_ID_BRIDGE => SurfaceKind::Bridge,
        SURFACE_ID_STAIRS => SurfaceKind::Stairs,
        SURFACE_ID_STAMP => SurfaceKind::TownGround,
        SURFACE_ID_WALL => SurfaceKind::Wall,
        SURFACE_ID_WATER => SurfaceKind::Water,
        SURFACE_ID_PROP_BASE.. => SurfaceKind::Prop,
        SURFACE_ID_BUILDING_BASE.. => SurfaceKind::Building,
        SURFACE_ID_OBJECT_BASE.. => SurfaceKind::Character,
        _ => SurfaceKind::Ground,
    }
}

/// Set in [`PixelBaseUniform::flags`] for [`LightingDebug::Albedo`].
pub const VIEW_ALBEDO: u32 = 1;

/// Uniform block bound to [`PixelBase`]. Layout matches `PixelBaseUniform`
/// in `surface.wesl` (16-byte aligned).
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct PixelBaseUniform {
    pub sun_dir: Vec4,
    pub origin_texels: IVec2,
    pub texels_per_metre: f32,
    pub flags: u32,
    /// x: a water texel's glint chance in 256 a step; y: the glint step.
    pub glint: UVec4,
    /// xyz: the camera, in the view's floating-origin metres.
    pub eye: Vec4,
    /// The roughness, metallic and reflectance of each kind of surface, in
    /// the order of [`SurfaceKind::ALL`], then of each of [`Material::ALL`].
    pub finishes: [Vec4; FINISH_ROWS],
    /// xy: added to a texel from the view's origin, the cloud deck's texel
    /// its light comes through; z: the deck's seed.
    pub cloud_at: IVec4,
    /// xyz: where the deck's tones begin; w: 1 when it casts shadows.
    pub cloud_edges: Vec4,
    /// x: macro variation strength, y: min roughness clamp (0.35),
    /// z: active texture layer count (0 in fallback mode), w: unused.
    pub tex_params: Vec4,
    /// Per-layer tile_size_m (metres per 128×128 tile), packed 4 per `Vec4`.
    pub tile_sizes: [Vec4; TILE_SIZE_ROWS],
    /// x, y: how far off the woods painted on the far terrain begin to show
    /// and are all there, in metres; z: the angle a canvas pixel covers, in
    /// radians; w unused.
    pub woods: Vec4,
    /// What metal mirrors: [`LightingState::mirrored`].
    pub mirrored: [Vec4; 3],
    /// Water: x, y: how deep it is when it begins to hide its bed and when it
    /// has, in metres; z: 1 when it is solid, in bands of colour; w unused.
    pub water: Vec4,
}

/// What of [`PixelBaseUniform`] the surface ID pass needs to leave out the same
/// shallow water.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, Default, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct WaterSeen {
    /// [`PixelBaseUniform::water`].
    pub look: Vec4,
    pub origin_texels: IVec2,
    pub texels_per_metre: f32,
}

/// [`PixelBaseUniform::water`], from `transitions.ron`.
pub fn water_look() -> Vec4 {
    let water = &bundled_transitions().water_depth;
    let solid = water.appearance == WaterAppearance::OpaqueDepthBands;
    Vec4::new(
        water.clear_above_m,
        water.opaque_below_m,
        f32::from(u8::from(solid)),
        0.0,
    )
}

impl PixelBaseUniform {
    pub fn from_lighting(
        lighting: &SurfaceLighting,
        origin: ChunkCoord,
        finishes: &SurfaceFinishes,
    ) -> Self {
        Self {
            sun_dir: lighting.sun_dir.normalize_or_zero().extend(0.0),
            origin_texels: origin_texels(origin),
            texels_per_metre: lighting.texels_per_metre,
            flags: 0,
            glint: UVec4::ZERO,
            eye: Vec4::ZERO,
            finishes: std::array::from_fn(|row| {
                let Finish {
                    roughness,
                    metallic,
                    reflectance,
                } = match SurfaceKind::ALL.get(row) {
                    Some(&kind) => finishes.0.finish(kind),
                    None => finishes.0.material(Material::ALL[row - KIND_ROWS]),
                };
                Vec4::new(roughness, metallic, reflectance, 0.0)
            }),
            cloud_at: IVec4::ZERO,
            cloud_edges: Vec4::ZERO,
            tex_params: Vec4::new(0.0, MIN_ROUGHNESS, 0.0, 0.0),
            tile_sizes: [Vec4::splat(3.0); TILE_SIZE_ROWS],
            woods: Vec4::ZERO,
            mirrored: [Vec4::ZERO; 3],
            water: water_look(),
        }
    }

    /// This uniform with the painted woods showing from `reach.0` metres and
    /// all there at `reach.1`, on a canvas whose pixels cover `pixel` radians.
    pub fn with_woods(self, reach: (f32, f32), pixel: f32) -> Self {
        Self {
            woods: Vec4::new(reach.0, reach.1, pixel, 0.0),
            ..self
        }
    }

    /// This uniform configured for `textures`.
    pub fn with_textures(self, textures: &SurfaceTexturesGpu) -> Self {
        Self {
            tex_params: Vec4::new(
                textures.macro_strength,
                MIN_ROUGHNESS,
                textures.layer_count as f32,
                0.0,
            ),
            tile_sizes: textures.tile_sizes,
            ..self
        }
    }

    /// This uniform with metal mirroring the sky and ground of `light`.
    pub fn with_mirrored(self, light: &LightingState) -> Self {
        Self {
            mirrored: light.mirrored().map(|colour| colour.extend(0.0)),
            ..self
        }
    }

    /// This uniform showing `debug`.
    pub fn with_debug(self, debug: LightingDebug) -> Self {
        Self {
            flags: match debug {
                LightingDebug::Lit => 0,
                LightingDebug::Albedo => VIEW_ALBEDO,
            },
            ..self
        }
    }

    /// This uniform with the shadows of `clouds`, if they cast any, on a
    /// ground placed from `origin`.
    pub fn with_clouds(self, clouds: &Clouds, origin: ChunkCoord) -> Self {
        let Some(deck) = clouds.deck.filter(|_| clouds.casts) else {
            return self;
        };
        Self {
            cloud_at: clouds
                .shading(GroundOrigin(origin))
                .extend(clouds.seed as i32)
                .extend(0),
            cloud_edges: Clouds::edges(Some(deck)),
            ..self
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

/// The sines of the angles between the eye's ray and the water from which it
/// shows the sky (about 20 degrees), and by which it shows all it will (3).
/// Between, the sky comes in by degrees: where it began at one angle there was
/// a ring on the water round the viewer. PLACEHOLDER.
pub const GRAZING_SIN: (f32, f32) = (0.35, 0.05);
/// The most of a water's texels that show the sky. PLACEHOLDER.
pub const GRAZING_MOST: f32 = 0.5;
/// How far from the eye water glints, in metres: about where a 0.25 m texel
/// shrinks below one canvas pixel at the 60° view. PLACEHOLDER.
pub const GLINT_REACH: f32 = 150.0;
/// The sun's glitter path: where the eye's ray, reflected off the water,
/// points within this cosine of the sun. PLACEHOLDER.
pub const GLITTER_COS: f32 = 0.9;
/// How many times likelier a glint is on the glitter path. PLACEHOLDER.
pub const GLITTER_BOOST: u32 = 8;

/// Distance (metres) at which textured terrain starts calming toward its
/// flat swatch. PLACEHOLDER, mirrored in `surface.wesl`.
pub const CALM_NEAR_M: f32 = 14.0;
/// Distance (metres) at which the calm-down reaches [`CALM_STRENGTH`].
pub const CALM_FAR_M: f32 = 45.0;
/// Peak blend of sampled albedo toward the flat swatch, and of the
/// tangent-space normal toward `(0, 0, 1)`.
pub const CALM_STRENGTH: f32 = 0.65;

/// `distance_calm` in `surface.wesl`: 0 inside [`CALM_NEAR_M`], then a
/// smoothstep up to [`CALM_STRENGTH`] at [`CALM_FAR_M`].
pub fn distance_calm(dist: f32) -> f32 {
    let t = ((dist - CALM_NEAR_M) / (CALM_FAR_M - CALM_NEAR_M)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t) * CALM_STRENGTH
}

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

/// How many of its 16 neighbours in a 4 by 4 square of world texels come
/// before this one, as a share: where a mix of more than this shows its second
/// colour. `bayer` in `dither.wesl`.
pub fn bayer(tx: i32, tz: i32) -> f32 {
    const ORDER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let place = ORDER[tz.rem_euclid(4) as usize][tx.rem_euclid(4) as usize];
    (f32::from(place) + 0.5) / 16.0
}

/// How much of water `depth` metres deep hides its bed, by
/// [`PixelBaseUniform::water`]. `water_hides` in `dither.wesl`.
pub fn water_hides(look: Vec4, depth: f32) -> f32 {
    if look.z > 0.5 {
        return f32::from(u8::from(depth > 0.0));
    }
    ((depth - look.x) / (look.y - look.x)).clamp(0.0, 1.0)
}

/// How much of the water shows the sky, for the sine of the angle the eye's ray
/// meets it at.
pub fn grazing(sine: f32) -> f32 {
    let t = ((GRAZING_SIN.0 - sine) / (GRAZING_SIN.0 - GRAZING_SIN.1)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t) * GRAZING_MOST
}

/// The base colour `surface.wesl` gives a water sample `depth` metres deep seen
/// from `eye`, near enough that a texel is no smaller than a canvas pixel, as a
/// palette index: the `deep` colour or the `shallow` by its depth and the
/// angle it is seen at, and the top step of the shallow's ramp where it glints.
/// The water lies flat.
pub fn water_albedo(
    palette: &Palette,
    (shallow, deep): (u8, u8),
    (world_pos, depth): (Vec3, f32),
    eye: Vec3,
    origin: ChunkCoord,
    lighting: &SurfaceLighting,
    glints: WaterGlints,
) -> u8 {
    let to_eye = eye - world_pos;
    let dist = to_eye.length();
    let v = to_eye / dist.max(1e-4);
    let [tx, _, tz] = world_texel(world_pos, lighting.texels_per_metre, origin_texels(origin));
    if glints.chance > 0 && dist < GLINT_REACH {
        let sun = lighting.sun_dir.normalize_or(Vec3::Y);
        let chance = if (-v).reflect(Vec3::Y).dot(sun) > GLITTER_COS {
            (glints.chance * GLITTER_BOOST).min(256)
        } else {
            glints.chance
        };
        // Fewer and fewer toward the end of their reach.
        let fade = ((GLINT_REACH - dist) / (GLINT_REACH * 0.5)).min(1.0);
        if water_glint(tx, tz, glints.step, (chance as f32 * fade) as u32) {
            return palette.shift(shallow, i32::from(u8::MAX));
        }
    }
    let deepness = (depth / water_look().y).clamp(0.0, 1.0) * (1.0 - grazing(v.y));
    match deepness > bayer(tx, tz) {
        true => deep,
        false => shallow,
    }
}

/// World-texel offset of `origin`'s top-left corner, using wrapping `i32`
/// arithmetic so floating-origin chunk rebases leave world texels invariant.
pub fn origin_texels(origin: ChunkCoord) -> IVec2 {
    IVec2::new(
        origin.x.wrapping_mul(CHUNK_TEXELS),
        origin.y.wrapping_mul(CHUNK_TEXELS),
    )
}

/// The world's material: Bevy's own, on the palette pixel base.
pub type SurfaceMaterial = ExtendedMaterial<StandardMaterial, PixelBase>;

/// The palette pixel base under Bevy's lighting. Its bindings start at 100,
/// past `StandardMaterial`'s.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct PixelBase {
    #[uniform(100)]
    pub uniform: PixelBaseUniform,
    #[texture(101)]
    pub ramp_texture: Handle<Image>,
    #[texture(102, dimension = "2d_array")]
    #[sampler(103)]
    pub albedo_textures: Handle<Image>,
    #[texture(104, dimension = "2d_array")]
    #[sampler(105)]
    pub normal_textures: Handle<Image>,
    #[texture(106, dimension = "2d_array")]
    #[sampler(107)]
    pub roughness_textures: Handle<Image>,
}

impl PixelBase {
    /// Builds a `PixelBase` bound to `ramps` and `textures`.
    pub fn new(
        uniform: PixelBaseUniform,
        ramp_texture: Handle<Image>,
        textures: &SurfaceTexturesGpu,
    ) -> Self {
        Self {
            uniform: uniform.with_textures(textures),
            ramp_texture,
            albedo_textures: textures.albedo.clone(),
            normal_textures: textures.normal.clone(),
            roughness_textures: textures.roughness.clone(),
        }
    }
}

impl MaterialExtension for PixelBase {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(format!("embedded://{SURFACE_SHADER_PATH}").into())
    }
}

/// The world's material on `pixel_base`, whose shader sets how rough,
/// metallic and shiny each surface is.
pub fn surface_material(pixel_base: PixelBase) -> SurfaceMaterial {
    ExtendedMaterial {
        base: StandardMaterial {
            // Cliff faces and far-terrain skirts are seen from both sides.
            cull_mode: None,
            ..default()
        },
        extension: pixel_base,
    }
}

/// Packs `(ramp, base_step, surface_id, flags)` into the `ATTRIBUTE_COLOR`
/// `[f32; 4]` expected by `surface.wesl` and `surface_id.wesl`, with no
/// terrain texture (`tex_layer = 0`, flat palette swatch fallback).
pub fn pack_surface_vertex(
    palette: &Palette,
    swatch_index: u8,
    surface_id: u16,
    flags: u8,
) -> [f32; 4] {
    pack_surface_vertex_textured(palette, swatch_index, surface_id, flags, 0)
}

/// Packs `(ramp, base_step, surface_id, flags | (tex_layer << 8))` into the
/// `ATTRIBUTE_COLOR` `[f32; 4]` expected by `surface.wesl` and `surface_id.wesl`.
/// `tex_layer == 0` selects the flat palette swatch fallback; `1..=255` selects
/// texture array layer `tex_layer - 1`.
pub fn pack_surface_vertex_textured(
    palette: &Palette,
    swatch_index: u8,
    surface_id: u16,
    flags: u8,
    tex_layer: u8,
) -> [f32; 4] {
    let swatch = &palette.swatches[usize::from(swatch_index)];
    [
        swatch.ramp as f32,
        swatch.step as f32,
        f32::from(surface_id),
        f32::from(u16::from(flags) | (u16::from(tex_layer) << 8)),
    ]
}

/// Steps a ramp has at most, the ramp texture's width.
pub const RAMP_STEPS: u32 = 5;

/// The swatch the painted woods are drawn in, as `surface.wesl` reads it: 1 and
/// its place in the ramp texture, so 0 is no trees. It has a number of its own:
/// above the flags in [`pack_surface_vertex_textured`]'s last one it would make
/// that too big for the graphics card to carry over a triangle without a bit
/// going astray.
pub fn pack_leaf(palette: &Palette, swatch_index: u8) -> f32 {
    let swatch = &palette.swatches[usize::from(swatch_index)];
    let place = swatch.ramp as u32 * RAMP_STEPS + swatch.step as u32;
    (place + 1) as f32
}

/// How many bits of a packed vertex's first number are its ramp, and where the
/// texture layer of its second ground begins: 20 bits in all, which every
/// graphics card carries over a triangle without one going astray.
pub const UNDER_SHIFT: u32 = 6;
pub const UNDER_LAYER_SHIFT: u32 = 14;
/// How far from one base step toward the next the whole of a share goes.
pub const SHARE_SPAN: f32 = 0.75;

/// A vertex packed by [`pack_surface_vertex_textured`] with the ground `under`
/// it: the ramp's number holds its place in the ramp texture, from 1, and its
/// texture layer, and the base step's holds its share.
pub fn with_under(mut packed: [f32; 4], palette: &Palette, under: Under) -> [f32; 4] {
    let place = pack_leaf(palette, under.colour) as u32;
    let layer = u32::from(under.layer);
    packed[0] += ((place << UNDER_SHIFT) | (layer << UNDER_LAYER_SHIFT)) as f32;
    packed[1] += under.share.clamp(0.0, 1.0) * SHARE_SPAN;
    packed
}

/// A vertex packed by [`pack_surface_vertex`], made of `material`.
pub fn with_material(mut packed: [f32; 4], material: Material) -> [f32; 4] {
    let place = Material::ALL.iter().position(|&m| m == material);
    let number = 1 + place.expect("every material is in the list") as u32;
    packed[3] += (number << MATERIAL_SHIFT) as f32;
    packed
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

/// What the surfaces look like now, but for the camera's place.
#[derive(SystemParam)]
pub(crate) struct SurfaceLook<'w> {
    lighting: Res<'w, SurfaceLighting>,
    light: Res<'w, LightingState>,
    finishes: Res<'w, SurfaceFinishes>,
    debug: Res<'w, LightingDebug>,
    glints: Option<Res<'w, WaterGlints>>,
    clouds: Res<'w, Clouds>,
    textures_gpu: Option<Res<'w, SurfaceTexturesGpu>>,
    settings: Res<'w, Settings>,
    far: Option<Res<'w, FarTerrain>>,
}

/// Keeps every [`PixelBase`]'s uniform, the ground's and the models', in sync with [`SurfaceLighting`],
/// [`super::ground::GroundOrigin`], the [`WaterGlints`] and the camera's
/// place. Runs after the camera is placed, so the water sees this frame's eye.
pub(crate) fn sync_surface_uniform(
    look: SurfaceLook,
    camera: Query<&Transform, With<crate::render::camera::WorldCamera>>,
    origin: Option<Res<super::ground::GroundOrigin>>,
    terrain_material: Option<Res<super::ground::TerrainMaterial>>,
    mut materials: ResMut<Assets<SurfaceMaterial>>,
    mut water: ResMut<WaterSeen>,
) {
    if terrain_material.is_none() {
        return;
    }
    let origin_coord = origin.map_or(ChunkCoord::new(0, 0), |o| o.0);
    let mut wanted = PixelBaseUniform::from_lighting(&look.lighting, origin_coord, &look.finishes)
        .with_debug(*look.debug)
        .with_woods(
            painted_from(&look.settings, look.far.is_some_and(|far| far.is_over())),
            PIXEL_RADIANS,
        )
        .with_mirrored(&look.light)
        .with_clouds(&look.clouds, origin_coord)
        .with_water(
            look.glints.map_or_else(WaterGlints::default, |g| *g),
            camera.single().map_or(Vec3::ZERO, |t| t.translation),
        );
    if let Some(textures) = look.textures_gpu.as_deref() {
        wanted = wanted.with_textures(textures);
    }
    water.set_if_neq(WaterSeen {
        look: wanted.water,
        origin_texels: wanted.origin_texels,
        texels_per_metre: wanted.texels_per_metre,
    });
    let stale: Vec<AssetId<SurfaceMaterial>> = (materials.iter())
        .filter(|(_, material)| material.extension.uniform != wanted)
        .map(|(id, _)| id)
        .collect();
    for id in stale {
        if let Some(mut material) = materials.get_mut(id) {
            material.extension.uniform = wanted;
        }
    }
}

/// The angle a canvas pixel covers in the third-person view, 60 degrees over
/// 640 pixels, in radians. In first person it is a little more, which only
/// makes the painted woods a little finer.
pub const PIXEL_RADIANS: f32 = 1.0 / 554.0;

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

/// The base colour `surface.wesl` gives a surface sample, as a palette index:
/// its unshaded `base_swatch` moved along its ramp by the ground noise at
/// `world_pos` and the shade step, as its `flags` say.
pub fn surface_albedo(
    palette: &Palette,
    base_swatch: u8,
    world_pos: Vec3,
    origin: ChunkCoord,
    flags: u8,
    texels_per_metre: f32,
) -> u8 {
    let noise = if flags & SURFACE_FLAG_GROUND_NOISE != 0 {
        let [tx, ty, tz] = world_texel(world_pos, texels_per_metre, origin_texels(origin));
        texel_noise_shift(tx, ty, tz)
    } else {
        0
    };
    let extra = if flags & SURFACE_FLAG_SHADE_STEP != 0 {
        -1
    } else {
        0
    };
    palette.shift(base_swatch, noise + extra)
}

/// World-space texture UV matching `surface_frame` in `surface.wesl`,
/// anchored to floating-origin texels so origin rebases leave fractional UVs
/// invariant.
pub fn world_surface_uv(
    world_pos: Vec3,
    normal: Vec3,
    tile_size_m: f32,
    texels_per_metre: f32,
    origin: IVec2,
) -> Vec2 {
    let tile_size = tile_size_m.max(0.1);
    let tpm = texels_per_metre.max(1e-4);
    let origin_m = origin.as_vec2() / tpm;
    let origin_phase = origin_m - (origin_m / tile_size).floor() * tile_size;
    let n = normal.normalize_or(Vec3::Y);
    let abs_n = n.abs();
    if abs_n.y >= 0.5 {
        (Vec2::new(world_pos.x, world_pos.z) + origin_phase) / tile_size
    } else {
        let v = -world_pos.y / tile_size;
        let u = if abs_n.x >= abs_n.z {
            let sign_u = if n.x >= 0.0 { -1.0 } else { 1.0 };
            sign_u * (world_pos.z + origin_phase.y) / tile_size
        } else {
            let sign_u = if n.z >= 0.0 { 1.0 } else { -1.0 };
            sign_u * (world_pos.x + origin_phase.x) / tile_size
        };
        Vec2::new(u, v)
    }
}

#[cfg(test)]
mod tests;
