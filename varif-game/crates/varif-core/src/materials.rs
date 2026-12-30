//! The materials file, `data/render/materials.ron` (Lighting System Spec B4
//! and B13): how rough, how metallic and how shiny each kind of surface is,
//! and each material a model's parts can be made of.
//! Only the view reads it; the rules never do.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

/// The materials file, in `data/`.
pub const MATERIALS_FILE: &str = "render/materials.ron";

/// The version of the format this reads.
pub const MATERIALS_FORMAT: u32 = 2;

/// The smoothest a surface may be. A smaller highlight sparkles as the
/// camera moves, at so few pixels. PLACEHOLDER.
pub const MIN_ROUGHNESS: f32 = 0.35;

/// A kind of surface with a finish of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SurfaceKind {
    Ground,
    Cliff,
    Road,
    Bridge,
    Stairs,
    TownGround,
    Wall,
    Water,
    Character,
    Building,
    Prop,
}

impl SurfaceKind {
    pub const ALL: [SurfaceKind; 11] = [
        SurfaceKind::Ground,
        SurfaceKind::Cliff,
        SurfaceKind::Road,
        SurfaceKind::Bridge,
        SurfaceKind::Stairs,
        SurfaceKind::TownGround,
        SurfaceKind::Wall,
        SurfaceKind::Water,
        SurfaceKind::Character,
        SurfaceKind::Building,
        SurfaceKind::Prop,
    ];

    /// Its name in the file.
    pub fn name(self) -> &'static str {
        match self {
            SurfaceKind::Ground => "ground",
            SurfaceKind::Cliff => "cliff",
            SurfaceKind::Road => "road",
            SurfaceKind::Bridge => "bridge",
            SurfaceKind::Stairs => "stairs",
            SurfaceKind::TownGround => "town_ground",
            SurfaceKind::Wall => "wall",
            SurfaceKind::Water => "water",
            SurfaceKind::Character => "character",
            SurfaceKind::Building => "building",
            SurfaceKind::Prop => "prop",
        }
    }
}

/// What part of a model is made of. It decides the part's finish in place of
/// its [`SurfaceKind`], so one model can have parts of several materials.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Material {
    Steel,
    WhiteGold,
    Leather,
    Cloth,
    Skin,
    Wood,
}

impl Material {
    pub const ALL: [Material; 6] = [
        Material::Steel,
        Material::WhiteGold,
        Material::Leather,
        Material::Cloth,
        Material::Skin,
        Material::Wood,
    ];

    /// Its name in the file.
    pub fn name(self) -> &'static str {
        match self {
            Material::Steel => "steel",
            Material::WhiteGold => "white_gold",
            Material::Leather => "leather",
            Material::Cloth => "cloth",
            Material::Skin => "skin",
            Material::Wood => "wood",
        }
    }
}

/// How a surface takes the light, each 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finish {
    /// How broad and faint its highlight is: [`MIN_ROUGHNESS`] or more.
    pub roughness: f32,
    pub metallic: f32,
    /// How much it shines seen straight on.
    pub reflectance: f32,
}

/// The materials file, read and checked: a finish for every kind of surface
/// and every material.
#[derive(Clone, Debug, PartialEq)]
pub struct Materials {
    surfaces: BTreeMap<SurfaceKind, Finish>,
    materials: BTreeMap<Material, Finish>,
}

impl Materials {
    pub fn finish(&self, kind: SurfaceKind) -> Finish {
        // `parse_materials` lets no file through without all of them.
        self.surfaces[&kind]
    }

    /// Changes one finish, to try it out.
    pub fn set(&mut self, kind: SurfaceKind, finish: Finish) {
        self.surfaces.insert(kind, finish);
    }

    pub fn material(&self, material: Material) -> Finish {
        // `parse_materials` lets no file through without all of them.
        self.materials[&material]
    }

    /// Changes one material's finish, to try it out.
    pub fn set_material(&mut self, material: Material, finish: Finish) {
        self.materials.insert(material, finish);
    }
}

/// What is wrong with a materials file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterialsError {
    Parse(String),
    Format(u32),
    UnknownSurface(String),
    MissingSurface(SurfaceKind),
    UnknownMaterial(String),
    MissingMaterial(Material),
    /// A number outside its range.
    Number {
        field: String,
        from: &'static str,
    },
    /// A kind of land as smooth as the water, or smoother.
    SmootherThanWater(SurfaceKind),
}

impl fmt::Display for MaterialsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MaterialsError::Parse(e) => write!(f, "{e}"),
            MaterialsError::Format(n) => {
                write!(f, "format {n}, but this reads format {MATERIALS_FORMAT}")
            }
            MaterialsError::UnknownSurface(name) => write!(f, "no surface is called {name:?}"),
            MaterialsError::MissingSurface(kind) => write!(f, "no finish for {:?}", kind.name()),
            MaterialsError::UnknownMaterial(name) => write!(f, "no material is called {name:?}"),
            MaterialsError::MissingMaterial(material) => {
                write!(f, "no finish for {:?}", material.name())
            }
            MaterialsError::Number { field, from } => write!(f, "{field} must be from {from} to 1"),
            MaterialsError::SmootherThanWater(kind) => {
                write!(f, "{} must be rougher than water", kind.name())
            }
        }
    }
}

impl std::error::Error for MaterialsError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: u32,
    surfaces: BTreeMap<String, Finish>,
    materials: BTreeMap<String, Finish>,
}

/// Refuses a finish with a number outside its range.
fn check_finish(name: &str, finish: &Finish) -> Result<(), MaterialsError> {
    for (part, value, least, from) in [
        ("roughness", finish.roughness, MIN_ROUGHNESS, "0.35"),
        ("metallic", finish.metallic, 0.0, "0"),
        ("reflectance", finish.reflectance, 0.0, "0"),
    ] {
        if !(least..=1.0).contains(&value) {
            let field = format!("{name}.{part}");
            return Err(MaterialsError::Number { field, from });
        }
    }
    Ok(())
}

/// Reads and checks the text of a materials file.
pub fn parse_materials(text: &str) -> Result<Materials, MaterialsError> {
    let raw: RawFile = ron::from_str(text).map_err(|e| MaterialsError::Parse(e.to_string()))?;
    if raw.format != MATERIALS_FORMAT {
        return Err(MaterialsError::Format(raw.format));
    }
    let mut finishes = BTreeMap::new();
    for (name, finish) in raw.surfaces {
        let kind = SurfaceKind::ALL
            .into_iter()
            .find(|kind| kind.name() == name)
            .ok_or_else(|| MaterialsError::UnknownSurface(name.clone()))?;
        check_finish(&name, &finish)?;
        finishes.insert(kind, finish);
    }
    if let Some(missing) = SurfaceKind::ALL
        .into_iter()
        .find(|kind| !finishes.contains_key(kind))
    {
        return Err(MaterialsError::MissingSurface(missing));
    }
    let water = finishes[&SurfaceKind::Water].roughness;
    if let Some((&kind, _)) = finishes
        .iter()
        .find(|(kind, finish)| **kind != SurfaceKind::Water && finish.roughness <= water)
    {
        return Err(MaterialsError::SmootherThanWater(kind));
    }
    let mut materials = BTreeMap::new();
    for (name, finish) in raw.materials {
        let material = Material::ALL
            .into_iter()
            .find(|material| material.name() == name)
            .ok_or_else(|| MaterialsError::UnknownMaterial(name.clone()))?;
        check_finish(&name, &finish)?;
        materials.insert(material, finish);
    }
    if let Some(missing) = Material::ALL
        .into_iter()
        .find(|material| !materials.contains_key(material))
    {
        return Err(MaterialsError::MissingMaterial(missing));
    }
    Ok(Materials {
        surfaces: finishes,
        materials,
    })
}
