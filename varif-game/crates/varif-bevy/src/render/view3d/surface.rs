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
//! [`surface_albedo`], [`water_albedo`]) mirror `surface.wesl` exactly so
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
    parse_materials, ChunkCoord, Finish, Materials, SurfaceKind, CHUNK_SIZE, MIN_ROUGHNESS,
};

use super::clouds::Clouds;
use super::ground::GroundOrigin;
use super::lighting::LightingDebug;
use super::terrain_textures::{SurfaceTexturesGpu, TILE_SIZE_ROWS};
use crate::render::palette::{LightMode, Palette};

/// Embedded path for the surface fragment shader.
pub const SURFACE_SHADER_PATH: &str = "varif_bevy/view3d/surface.wesl";

/// The surface fragment shader source.
pub const SURFACE_SHADER_SOURCE: &str = include_str!("surface.wesl");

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
/// In the shadow of the far horizon (step 57): no sun or moon reaches it.
/// Baked per far quad from its corners' horizon angles.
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
const MATERIALS_RON: &str = include_str!("../../../../../data/render/materials.ron");

/// How each kind of surface takes the light: the materials file, or what the
/// dev menu has made of it.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct SurfaceFinishes(pub Materials);

impl Default for SurfaceFinishes {
    fn default() -> Self {
        SurfaceFinishes(parse_materials(MATERIALS_RON).expect("the built-in materials file reads"))
    }
}

/// How many rows [`PixelBaseUniform::finishes`] has: a kind of surface each.
pub const FINISH_ROWS: usize = SurfaceKind::ALL.len();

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
    /// Each kind of surface's roughness, metallic and reflectance, in the
    /// order of [`SurfaceKind::ALL`].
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
            finishes: SurfaceKind::ALL.map(|kind| {
                let Finish {
                    roughness,
                    metallic,
                    reflectance,
                } = finishes.0.finish(kind);
                Vec4::new(roughness, metallic, reflectance, 0.0)
            }),
            cloud_at: IVec4::ZERO,
            cloud_edges: Vec4::ZERO,
            tex_params: Vec4::new(0.0, MIN_ROUGHNESS, 0.0, 0.0),
            tile_sizes: [Vec4::splat(3.0); TILE_SIZE_ROWS],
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

/// The base colour `surface.wesl` gives a water sample seen from `eye`, as a
/// palette index: [`surface_albedo`]'s, a step lighter at a grazing angle,
/// and the ramp's top step where it glints. The water lies flat.
pub fn water_albedo(
    palette: &Palette,
    base_swatch: u8,
    world_pos: Vec3,
    eye: Vec3,
    origin: ChunkCoord,
    lighting: &SurfaceLighting,
    glints: WaterGlints,
) -> u8 {
    let to_eye = eye - world_pos;
    let dist = to_eye.length();
    let v = to_eye / dist.max(1e-4);
    let grazing = i32::from(v.y < GRAZING_SIN);
    if glints.chance > 0 && dist < GLINT_REACH {
        let sun = lighting.sun_dir.normalize_or(Vec3::Y);
        let chance = if (-v).reflect(Vec3::Y).dot(sun) > GLITTER_COS {
            (glints.chance * GLITTER_BOOST).min(256)
        } else {
            glints.chance
        };
        let [tx, _, tz] = world_texel(world_pos, lighting.texels_per_metre, origin_texels(origin));
        if water_glint(tx, tz, glints.step, chance) {
            return palette.shift(base_swatch, i32::from(u8::MAX));
        }
    }
    palette.shift(base_swatch, grazing)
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
    finishes: Res<'w, SurfaceFinishes>,
    debug: Res<'w, LightingDebug>,
    glints: Option<Res<'w, WaterGlints>>,
    clouds: Res<'w, Clouds>,
    textures_gpu: Option<Res<'w, SurfaceTexturesGpu>>,
}

/// Keeps [`PixelBase`]'s uniform in sync with [`SurfaceLighting`],
/// [`super::ground::GroundOrigin`], the [`WaterGlints`] and the camera's
/// place. Runs after the camera is placed, so the water sees this frame's eye.
pub(crate) fn sync_surface_uniform(
    look: SurfaceLook,
    camera: Query<&Transform, With<crate::render::camera::WorldCamera>>,
    origin: Option<Res<super::ground::GroundOrigin>>,
    terrain_material: Option<Res<super::ground::TerrainMaterial>>,
    mut materials: ResMut<Assets<SurfaceMaterial>>,
) {
    let Some(terrain_material) = terrain_material else {
        return;
    };
    let origin_coord = origin.map_or(ChunkCoord::new(0, 0), |o| o.0);
    let mut wanted = PixelBaseUniform::from_lighting(&look.lighting, origin_coord, &look.finishes)
        .with_debug(*look.debug)
        .with_clouds(&look.clouds, origin_coord)
        .with_water(
            look.glints.map_or_else(WaterGlints::default, |g| *g),
            camera.single().map_or(Vec3::ZERO, |t| t.translation),
        );
    if let Some(textures) = look.textures_gpu.as_deref() {
        wanted = wanted.with_textures(textures);
    }
    if let Some(material) = materials.get(&terrain_material.0) {
        if material.extension.uniform == wanted {
            return;
        }
    }
    if let Some(mut material) = materials.get_mut(&terrain_material.0) {
        material.extension.uniform = wanted;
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
mod tests {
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
        let all = SURFACE_FLAG_GROUND_NOISE | SURFACE_FLAG_SHADE_STEP | SURFACE_FLAG_FAR_SHADOW;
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
                assert_eq!(albedo(index, at, SURFACE_FLAG_FAR_SHADOW), index as u8);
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
            let a = water_albedo(&palette, river, at_a, eye_a, origin_a, &lighting, glints);
            let b = water_albedo(
                &palette,
                river,
                at_a + delta,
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
                        river,
                        at,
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
                    let at =
                        Vec3::new(i as f32 * 0.25 - 10.0 + 0.125, 0.0, -10.0 - j as f32 * 0.25);
                    if water_albedo(
                        &palette,
                        river,
                        at,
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
                        river,
                        at,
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

    /// Seen at a grazing angle the water shows the sky: one step lighter.
    #[test]
    fn grazing_water_shows_the_sky() {
        let palette = Palette::bundled();
        let (river, _) = water_colours(&palette);
        let lighting = SurfaceLighting::default();
        let origin = ChunkCoord::new(0, 0);
        let none = WaterGlints::default();
        let at = Vec3::new(0.125, 0.0, -40.125);
        let plain = river;
        let steep = water_albedo(
            &palette,
            river,
            at,
            Vec3::new(0.0, 30.0, 0.0),
            origin,
            &lighting,
            none,
        );
        let grazing = water_albedo(
            &palette,
            river,
            at,
            Vec3::new(0.0, 2.0, 0.0),
            origin,
            &lighting,
            none,
        );
        assert_eq!(steep, plain);
        assert_eq!(grazing, palette.shift(plain, 1));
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

        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => Ok(String::new()),
            });
        let id = |n: u128| AssetId::from(bevy::asset::uuid::Uuid::from_u128(n));
        for (n, name, source) in [
            (
                1,
                "forward_io",
                "struct VertexOutput { @builtin(position) position: vec4<f32>, @location(0) world_position: vec4<f32>, @location(1) world_normal: vec3<f32>, @location(5) color: vec4<f32>, }
                 struct FragmentOutput { @location(0) color: vec4<f32>, }",
            ),
            (
                2,
                "pbr_types",
                "struct StandardMaterial { base_color: vec4<f32>, reflectance: vec3<f32>, perceptual_roughness: f32, metallic: f32, }
                 struct PbrInput { material: StandardMaterial, N: vec3<f32>, directional_shadow_factor: f32, }",
            ),
            (
                3,
                "pbr_fragment",
                "import bevy_pbr::render::forward_io::VertexOutput;
                 import bevy_pbr::render::pbr_types::{PbrInput, StandardMaterial};
                 fn pbr_input_from_standard_material(in: VertexOutput, is_front: bool) -> PbrInput { return PbrInput(StandardMaterial(in.color, vec3<f32>(0.5), 0.5, 0.0), in.world_normal, 1.0); }",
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
        let defs = [
            ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), 3),
            ShaderDefVal::Bool("VERTEX_COLORS".into(), true),
        ];
        let wgsl = cache
            .get(0, id(5), &defs)
            .expect("surface.wesl compiles through Bevy's WESL cache");
        super::super::tests::validate_wgsl(&wgsl);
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
}
