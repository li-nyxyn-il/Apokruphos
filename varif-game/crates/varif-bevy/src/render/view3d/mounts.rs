//! What people ride, drawn: a horse, or whatever else the party has tamed
//! ([`varif_core::taming`]), and the wild animals and the led ones that the
//! player can walk up to (Casimir, 31 Dec 2026: "I should be able to tame bison
//! and ride them").
//!
//! - **Wild ones** that can be tamed are offered food through
//!   [`super::reach`], whether the bubble's own or one of a great herd, and
//!   whoever is not good enough with animals is told so when they try.
//! - **The party's own** walk behind it while nobody rides
//!   ([`super::company`]), and the player gets up on one by walking up to it.

use std::collections::BTreeMap;

use bevy::prelude::*;
use varif_core::taming::Wild;
use varif_core::{mob, Command, MobId, PersonId, Season, World as VarifWorld, HORSE};

use super::camp::beast_mesh;
use super::company::Travellers;
use super::fauna::herds::Herds;
use super::ground::ViewFocus;
use super::mob_model::{model_mesh, Glide, MobModel};
use super::reach::{ReachSet, Thing, Use, WithinReach, REACH};
use crate::game::level::{ActiveBubble, FreeWalk, LevelAction};
use crate::game::GameWorld;
use crate::render::palette::Palette;

/// How high above the ground a rider's feet are, in metres: on a horse, and on
/// anything broader. PLACEHOLDER.
pub const SADDLE: f32 = 0.75;
const BROAD_SADDLE: f32 = 1.0;

/// How wide and high a click on an animal may fall, in metres. PLACEHOLDER.
const ANIMAL: (f32, f32) = (1.1, 1.8);

/// How high a rider sits on `kind`.
pub(super) fn saddle_of(kind: &str) -> f32 {
    if kind == HORSE {
        SADDLE
    } else {
        BROAD_SADDLE
    }
}

/// The species `id` rides when the party does. A horse for whoever has none:
/// only the dev menu can have them ride.
pub(super) fn mount_kind(world: &VarifWorld, id: PersonId) -> &'static str {
    world
        .mount_of(id)
        .map_or(HORSE, |animal| kind_of(&animal.mob))
}

/// The key of a species, for as long as the game runs.
pub(super) fn kind_of(id: &MobId) -> &'static str {
    mob(id).map_or(HORSE, |def| def.id.as_str())
}

/// The models of the animals people ride, by species.
#[derive(Default)]
pub(crate) struct Mounts(BTreeMap<&'static str, Handle<Mesh>>);

impl Mounts {
    /// The model of `kind`, standing on the origin and facing north (−Z).
    pub(super) fn mesh(
        &mut self,
        kind: &'static str,
        palette: &Palette,
        meshes: &mut Assets<Mesh>,
    ) -> Handle<Mesh> {
        let made = || {
            let wild = mob(&MobId::new(kind)).filter(|_| kind != HORSE);
            meshes.add(match wild {
                Some(def) => model_mesh(def, palette, Season::Summer),
                None => beast_mesh(palette),
            })
        };
        self.0.entry(kind).or_insert_with(made).clone()
    }
}

/// Adds the offers to the 3D view.
pub(crate) fn build_mounts(app: &mut App) {
    app.add_systems(
        Update,
        (offer_the_wild_ones, offer_our_own)
            .in_set(ReachSet::Offer)
            .run_if(resource_exists::<GameWorld>),
    );
}

fn animal(cell: varif_core::WorldCell, offset: Vec2, words: String, does: Use) -> Thing {
    let (radius, height) = ANIMAL;
    Thing {
        cell,
        offset,
        radius,
        height,
        words,
        does,
    }
}

/// Offers food to the wild animals in reach that somebody could tame.
fn offer_the_wild_ones(
    game: Res<GameWorld>,
    bubble: Option<Res<ActiveBubble>>,
    focus: Option<Res<ViewFocus>>,
    herds: Option<Res<Herds>>,
    models: Query<(&MobModel, &Glide)>,
    mut offered: ResMut<WithinReach>,
) {
    let bubble = bubble.as_deref().and_then(|bubble| bubble.0.as_ref());
    let (Some(bubble), Some(focus)) = (bubble, focus) else {
        return;
    };
    let world = &game.0;
    if !world.in_the_wild() || world.camped || world.ride.is_some() || world.fight.is_some() {
        return;
    }
    let mut offer = |kind: &MobId, (cell, offset), wild: Wild| {
        if mob(kind).is_none_or(|def| def.taming.is_none()) {
            return;
        }
        let name = kind.name().to_lowercase();
        let fed = world.fed.iter().any(|fed| fed.who == wild.id());
        let words = match world.meals_to_tame(kind, wild.id()) {
            Some(1) if fed => format!("hold out food and lead the {name} away"),
            _ if fed => format!("hold out more food to the {name}"),
            _ => format!("hold out food to the {name}"),
        };
        let does = Use::Level(LevelAction::Tame(wild));
        offered.0.push(animal(cell, offset, words, does));
    };
    for (model, glide) in &models {
        if let Some(one) = bubble.mobs.iter().find(|m| m.uid == model.0) {
            let place = glide.place();
            offer(&one.def, (place.cell, place.offset), Wild::Roaming(one.uid));
        }
    }
    for (wild, kind, at) in herds.iter().flat_map(|herds| herds.within(&focus, REACH)) {
        offer(kind, at, wild);
    }
}

/// Offers the player the animals the party leads, while it stands still.
fn offer_our_own(
    company: Option<Res<Travellers>>,
    walk: Option<Res<FreeWalk>>,
    mut offered: ResMut<WithinReach>,
) {
    let still = walk.is_none_or(|walk| walk.way.is_none());
    let Some(company) = company.filter(|company| still && !company.player_rides) else {
        return;
    };
    for led in &company.led {
        let kind = MobId::new(led.kind).name().to_lowercase();
        let words = format!("get up on {} the {kind}", led.name);
        let ride = Command::Ride {
            name: led.name.clone(),
        };
        offered
            .0
            .push(animal(led.at.0, led.at.1, words, Use::Command(ride)));
    }
}
