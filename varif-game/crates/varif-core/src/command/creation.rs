//! Character creation: who the player is, chosen before the journey starts.

use super::*;
use crate::character::{Akstada, Blood, Heritage, Tongue, MAX_AGE, MIN_AGE};

/// What the player chooses about themselves for a new game
/// ([`Command::ConfigurePlayer`]). The rest of the sheet, the pack with it,
/// stays as the world's data gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSetup {
    pub name: String,
    pub age: u32,
    pub blood: Blood,
    pub heritage: Heritage,
    pub akstada: Akstada,
    /// In the order they were chosen, with no repeats.
    pub tongues: Vec<Tongue>,
    pub background: String,
    pub primary: FactionId,
    pub secondary: Vec<FactionId>,
    /// See [`World::perilous_roads`].
    #[serde(default)]
    pub perilous_roads: bool,
}

impl PlayerSetup {
    /// The player as they are in `world`, to start choosing from. `None` when
    /// the world has no player with a sheet.
    pub fn of(world: &World) -> Option<PlayerSetup> {
        let person = world.player()?;
        let sheet = person.sheet.as_ref()?;
        Some(PlayerSetup {
            name: person.name.clone(),
            age: sheet.age.clamp(MIN_AGE, MAX_AGE),
            blood: sheet.blood,
            heritage: sheet.heritage,
            akstada: sheet.akstada,
            tongues: sheet.tongues.clone(),
            background: sheet.background.clone(),
            primary: sheet.primary.clone(),
            secondary: sheet.secondary.clone(),
            perilous_roads: world.perilous_roads,
        })
    }
}

impl World {
    /// The factions a new player can belong to: those they can join, and any
    /// the player in the world's data has already. In the table's order.
    pub fn player_factions(&self) -> Vec<&Faction> {
        let sheet = self.player().and_then(|person| person.sheet.as_ref());
        self.factions
            .iter()
            .filter(|faction| {
                (faction.joinable && self.is_active(&faction.id))
                    || sheet.is_some_and(|sheet| sheet.belongs_to(&faction.id))
            })
            .collect()
    }

    pub(super) fn configure_player(
        &mut self,
        setup: PlayerSetup,
    ) -> Result<Vec<Event>, CommandError> {
        if self.journey_started {
            return Err(CommandError::JourneyStarted);
        }
        let name = setup.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(CommandError::EmptyPlayerName);
        }
        let id = self.player_id().ok_or(CommandError::NoPlayer)?;
        let mut sheet = self.people[id.index()]
            .sheet
            .clone()
            .ok_or(CommandError::NoPlayer)?;
        let open = self.player_factions();
        for faction in std::iter::once(&setup.primary).chain(&setup.secondary) {
            if self.faction(faction).is_none() {
                return Err(CommandError::UnknownFaction(faction.clone()));
            }
            if !open.iter().any(|entry| entry.id == *faction) {
                return Err(CommandError::NotJoinable(faction.clone()));
            }
        }
        sheet.age = setup.age;
        sheet.blood = setup.blood;
        sheet.heritage = setup.heritage;
        sheet.akstada = setup.akstada;
        sheet.tongues = setup.tongues;
        sheet
            .learning
            .retain(|entry| !sheet.tongues.contains(&entry.tongue));
        sheet
            .scholar
            .retain(|tongue| sheet.tongues.contains(tongue));
        sheet.background = setup.background.trim().to_string();
        sheet.primary = setup.primary;
        sheet.secondary = setup.secondary;
        sheet.check().map_err(CommandError::BadSheet)?;

        self.perilous_roads = setup.perilous_roads;
        let person = &mut self.people[id.index()];
        person.name = name.clone();
        person.sheet = Some(sheet);
        Ok(vec![Event::PlayerConfigured {
            person: id,
            name,
            on: self.date,
        }])
    }
}
