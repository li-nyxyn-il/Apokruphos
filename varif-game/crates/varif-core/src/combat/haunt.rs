//! Haunting (combat spec 9.1, milestone C8).
//!
//! Decided (Casimir, 8 Dec 2026): a wraith that is not spiritually
//! eradicated haunts the player. A haunt starts when wraiths defeat the
//! party ([`super::Fate::Haunt`], their default), when a rite against a
//! spirit is performed wrongly, and when a kryptid's body is slain with an
//! ordinary weapon. It is a dormant, flat, passive debuff that only the
//! proper rites remove. The haunting spirit attacks again when the player
//! spends more than one night in a row in the mountains, and whenever the
//! party meets new wraiths. A spirit that only withdraws starts nothing.
//! Haunts stack as separate records, and their debuffs add, up to a cap.
//!
//! Each haunt is a [`Haunt`] on [`World::haunts`]. Nothing here draws a
//! random number, so the same seed and commands give the same haunts.

use super::scene::{every_row, open_field, ActiveFight, FightCause, FOES, SCENE_WIDTH};
use super::{
    ActorKey, AiProfile, Cell, CombatEvent, Combatant, Fight, RiteUnmoved, Side, WARD_ROUNDS,
};
use crate::calendar::Date;
use crate::command::{CommandError, Event};
use crate::ids::PersonId;
use crate::mob::{mob, MobId, Spirit};
use crate::rites::{RiteLore, RiteOdds};
use crate::rng::{derive, Rng, DOMAIN_CAMP_RITE};
use crate::world::{TimeMode, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What one haunt takes off the player's maximum resilience. PLACEHOLDER
/// (combat spec 9.1).
pub const HAUNT_RESILIENCE_PENALTY: u32 = 10;

/// The most all haunts together take off the player's maximum resilience
/// (Decided, Casimir 8 Dec 2026).
pub const MAX_HAUNT_PENALTY: u32 = 30;

/// A night spent at a place this high or higher, in metres, is a night in
/// the mountains. PLACEHOLDER: the threshold is to be set later (Decided,
/// 8 Dec 2026), and few places have an elevation yet.
pub const MOUNTAIN_ELEVATION: u32 = 1000;

/// Mountain nights in a row that bring a haunting spirit back: more than
/// one (Decided, 8 Dec 2026).
pub const MOUNTAIN_NIGHTS_TO_RETURN: u8 = 2;

/// What started a haunt (combat spec 9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HauntSource {
    /// Wraiths beat the party and gave the player [`super::Fate::Haunt`].
    WraithDefeat,
    /// A rite against the spirit was performed wrongly.
    IncorrectRite,
    /// A kryptid's body was slain with an ordinary weapon.
    KryptidBodySlain,
}

impl HauntSource {
    pub fn name(self) -> &'static str {
        match self {
            HauntSource::WraithDefeat => "a defeat by wraiths",
            HauntSource::IncorrectRite => "a rite performed wrongly",
            HauntSource::KryptidBodySlain => "a kryptid's body slain",
        }
    }
}

/// Whether a haunting spirit is lying quiet or has come back to fight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HauntState {
    /// Quiet: only the passive debuff.
    #[default]
    Dormant,
    /// Come back to attack: in a fight now, or about to open one.
    Reemerged,
}

/// One spirit haunting the player (combat spec 9.1). There is no intensity
/// and no stage: while it lasts it takes a flat
/// [`HAUNT_RESILIENCE_PENALTY`] off the player's maximum resilience.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Haunt {
    /// A stable id for this spirit, for rites to name.
    pub spirit: u32,
    /// The spirit's definition, so that it can come back as a fighter.
    pub mob: MobId,
    pub source: HauntSource,
    pub state: HauntState,
    /// Nights in a row the player has spent in the mountains since the
    /// haunt began or the spirit last came back.
    pub mountain_nights: u8,
    pub started_on: Date,
    /// The last night a rite was spoken over it in camp, as
    /// [`World::rite_night`] counts them. A spirit hears one a night.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rite_night: Option<u64>,
}

/// A rite someone in camp could speak now over a spirit that haunts the
/// player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CampRite {
    pub speaker: PersonId,
    pub spirit: u32,
    pub mob: MobId,
    pub odds: RiteOdds,
}

impl World {
    /// What the haunts together take off the player's maximum resilience
    /// now.
    pub fn haunt_debuff(&self) -> u32 {
        (self.haunts.len() as u32)
            .saturating_mul(HAUNT_RESILIENCE_PENALTY)
            .min(MAX_HAUNT_PENALTY)
    }

    /// The haunt of spirit `spirit`, if it still haunts.
    pub fn haunt(&self, spirit: u32) -> Option<&Haunt> {
        self.haunts.iter().find(|h| h.spirit == spirit)
    }

    /// Brings the player's maximum resilience in line with the haunts: it
    /// goes down by what a new haunt adds and back up when one ends. Current
    /// resilience is held to the new maximum, so fortitude falls too. It
    /// does not rise again when the maximum does: a night's rest brings it
    /// back.
    fn sync_haunt_debuff(&mut self) {
        let want = self.haunt_debuff();
        let had = self.haunt_penalty;
        if want == had {
            return;
        }
        self.haunt_penalty = want;
        let Some(sheet) = self
            .player_id()
            .and_then(|id| self.people.get_mut(id.index()))
            .and_then(|p| p.sheet.as_mut())
        else {
            return;
        };
        if want > had {
            sheet.resilience_max = sheet.resilience_max.saturating_sub(want - had);
        } else {
            sheet.resilience_max = sheet.resilience_max.saturating_add(had - want);
        }
        sheet.resilience = sheet.resilience.min(sheet.max_resilience());
    }

    /// Starts a haunt of a spirit of kind `mob` (combat spec 9.1). When the
    /// spirit is `fighter` in the fight in progress and already haunts the
    /// player, nothing new starts: each spirit haunts once.
    pub(crate) fn start_haunt(
        &mut self,
        mob: MobId,
        source: HauntSource,
        fighter: Option<ActorKey>,
    ) -> Vec<Event> {
        if let (Some(key), Some(active)) = (fighter, self.fight.as_ref()) {
            if active.haunters.contains_key(&key) {
                return Vec::new();
            }
        }
        let spirit = self.next_spirit_id;
        self.next_spirit_id = self.next_spirit_id.wrapping_add(1);
        self.haunts.push(Haunt {
            spirit,
            mob: mob.clone(),
            source,
            state: HauntState::Dormant,
            mountain_nights: 0,
            started_on: self.date,
            rite_night: None,
        });
        if let (Some(key), Some(active)) = (fighter, self.fight.as_mut()) {
            active.haunters.insert(key, spirit);
        }
        self.sync_haunt_debuff();
        vec![Event::HauntStarted {
            spirit,
            mob,
            source,
        }]
    }

    /// Ends the haunt of `spirit`: a proper rite has eradicated it. `None`
    /// when no such spirit haunts the player.
    fn end_haunt(&mut self, spirit: u32) -> Option<Event> {
        let at = self.haunts.iter().position(|h| h.spirit == spirit)?;
        let haunt = self.haunts.remove(at);
        self.sync_haunt_debuff();
        Some(Event::HauntEnded {
            spirit,
            mob: haunt.mob,
        })
    }

    /// See [`crate::Command::LiftHaunt`].
    pub(crate) fn lift_haunt(&mut self, spirit: u32) -> Result<Vec<Event>, CommandError> {
        self.end_haunt(spirit)
            .map(|event| vec![event])
            .ok_or(CommandError::UnknownHaunt(spirit))
    }

    /// The night now, counted from noon to noon so that midnight does not
    /// give a spirit's hearers a second try.
    pub fn rite_night(&self) -> u64 {
        (self.absolute_minute() + 12 * 60) / (24 * 60)
    }

    /// The rite `speaker` could speak in camp over the haunting spirit
    /// `spirit`, with its odds, or why they can't.
    pub fn camp_rite(&self, speaker: PersonId, spirit: u32) -> Result<CampRite, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        let haunt = self
            .haunt(spirit)
            .ok_or(CommandError::UnknownHaunt(spirit))?;
        let person = self
            .person(speaker)
            .ok_or(CommandError::UnknownPerson(speaker))?;
        if !self.party_members().contains(&speaker) {
            return Err(CommandError::NotInParty(speaker));
        }
        let sheet = person.sheet.as_ref();
        let lore = RiteLore {
            kraiark: self.is_kraiark(speaker),
            ..sheet.map(RiteLore::from_sheet).unwrap_or_default()
        };
        let over_self = self.player_id() == Some(speaker);
        let odds = lore
            .camp_odds(sheet.map_or(0, |s| s.willpower()), &haunt.mob, over_self)
            .ok_or(CommandError::DoesNotKnowLitany(speaker))?;
        let daemon = mob(&haunt.mob).is_some_and(|def| def.spirit == Some(Spirit::Daemon));
        if daemon && !lore.kraiark {
            return Err(CommandError::RiteUnheard(RiteUnmoved::NeedsKraiark));
        }
        if haunt.rite_night == Some(self.rite_night()) {
            return Err(CommandError::RiteTriedTonight);
        }
        Ok(CampRite {
            speaker,
            spirit,
            mob: haunt.mob.clone(),
            odds,
        })
    }

    /// Every rite the party could speak in camp now: the oldest haunt first,
    /// and for each the surest speaker first.
    pub fn camp_rites(&self) -> Vec<CampRite> {
        let party = self.party_members();
        let mut rites = Vec::new();
        for haunt in &self.haunts {
            let mut over_it: Vec<CampRite> = party
                .iter()
                .filter_map(|id| self.camp_rite(*id, haunt.spirit).ok())
                .collect();
            over_it.sort_by_key(|rite| std::cmp::Reverse(rite.odds.chance));
            rites.extend(over_it);
        }
        rites
    }

    /// See [`crate::Command::SpeakRite`].
    pub(crate) fn speak_rite(
        &mut self,
        speaker: PersonId,
        spirit: u32,
    ) -> Result<Vec<Event>, CommandError> {
        let rite = self.camp_rite(speaker, spirit)?;
        let night = self.rite_night();
        let roll = derive(
            self.game_seed(),
            DOMAIN_CAMP_RITE,
            &[u64::from(spirit), night],
        );
        let correct = Rng::new(roll).chance(rite.odds.chance);
        let mut events = vec![Event::RiteSpoken {
            speaker,
            spirit,
            mob: rite.mob,
            correct,
        }];
        if correct {
            events.extend(self.end_haunt(spirit));
            events.extend(self.hear_litany(speaker));
            events.extend(self.spoke_in_earnest(speaker));
            return Ok(events);
        }
        if let Some(haunt) = self.haunts.iter_mut().find(|h| h.spirit == spirit) {
            haunt.rite_night = Some(night);
            haunt.mountain_nights = 0;
            haunt.state = HauntState::Reemerged;
        }
        events.extend(self.haunt_attack().into_iter().flatten());
        Ok(events)
    }

    /// Having the litany spoken over them teaches it to the player, if they
    /// did not speak it themselves or know it already.
    pub(crate) fn hear_litany(&mut self, speaker: PersonId) -> Option<Event> {
        let player = self.player_id().filter(|id| *id != speaker)?;
        let sheet = self.people.get_mut(player.index())?.sheet.as_mut()?;
        if sheet.litany {
            return None;
        }
        sheet.learn_litany();
        Some(Event::LitanyTaught { person: speaker })
    }

    /// The spirit on the winning side `winner` that haunts the player after
    /// a defeat: its leader if that is a spirit, else the first spirit of
    /// it. With none, nothing haunts.
    pub(super) fn haunting_winner(&self, winner: Side) -> Option<(ActorKey, MobId)> {
        let active = self.fight.as_ref()?;
        let spirit = |key: ActorKey| {
            let id = active.mob_of(key)?;
            mob(id)
                .filter(|def| def.spirit.is_some())
                .map(|_| (key, id.clone()))
        };
        let fight = &active.fight;
        fight
            .ai
            .leader_of(fight, winner)
            .and_then(spirit)
            .or_else(|| {
                fight
                    .fighters
                    .values()
                    .filter(|f| f.side == winner)
                    .find_map(|f| spirit(f.key))
            })
    }

    /// Haunts started by the rites the party performed wrongly in the round
    /// just played (combat spec 9.1). A wrong rite at a spirit starts a
    /// haunt of that spirit, once; at anything else it does nothing.
    pub(super) fn haunts_from_wrong_rites(&mut self, round: &[CombatEvent]) -> Vec<Event> {
        let Some(active) = self.fight.as_ref() else {
            return Vec::new();
        };
        let mut wrong: Vec<(ActorKey, MobId)> = Vec::new();
        for event in round {
            let CombatEvent::RiteResolved {
                actor,
                target,
                correct: false,
                ..
            } = event
            else {
                continue;
            };
            let by_party = active
                .fight
                .fighter(*actor)
                .is_some_and(|f| f.side == Side::PARTY);
            let Some(id) = active.mob_of(*target) else {
                continue;
            };
            let is_spirit = mob(id).is_some_and(|def| def.spirit.is_some());
            if by_party && is_spirit && !wrong.iter().any(|(k, _)| k == target) {
                wrong.push((*target, id.clone()));
            }
        }
        let mut events = Vec::new();
        for (key, id) in wrong {
            events.extend(self.start_haunt(id, HauntSource::IncorrectRite, Some(key)));
        }
        events
    }

    /// Settles the haunts of the spirits in a fight that has ended (combat
    /// spec 9.1): one banished by a rite or a spirit-bane blow is
    /// eradicated, and its haunt ends. Any other goes back to lying quiet,
    /// its count of mountain nights at 0, whoever won.
    pub(super) fn settle_haunters(&mut self, active: &ActiveFight) -> Vec<Event> {
        let mut events = Vec::new();
        for (key, spirit) in &active.haunters {
            let banished = active.fight.fighter(*key).is_some_and(|f| f.banished);
            if banished {
                events.extend(self.end_haunt(*spirit));
                continue;
            }
            let Some(haunt) = self.haunts.iter_mut().find(|h| h.spirit == *spirit) else {
                continue;
            };
            if haunt.state == HauntState::Reemerged {
                haunt.state = HauntState::Dormant;
                haunt.mountain_nights = 0;
                events.push(Event::HauntDormant {
                    spirit: *spirit,
                    mob: haunt.mob.clone(),
                });
            }
        }
        events
    }

    /// How high the party is, in metres, for the mountain nights: the place
    /// it is at, or on a road the nearer end of it. `None` where that is not
    /// set.
    pub fn party_elevation(&self) -> Option<u32> {
        let at = match self.journey {
            Some(j)
                if u64::from(j.walked.walk_minutes()) * 2 < u64::from(j.length.walk_minutes()) =>
            {
                j.from
            }
            Some(j) => j.to,
            None => self.party_at,
        };
        self.place(at).and_then(|p| p.elevation)
    }

    /// True when the party is in the mountains now.
    pub fn in_the_mountains(&self) -> bool {
        self.party_elevation()
            .is_some_and(|metres| metres >= MOUNTAIN_ELEVATION)
    }

    /// A night has ended (the date rolled over): every quiet haunt counts
    /// it if it was spent in the mountains, and one whose count passes one
    /// comes back to attack. A night on lower ground starts the count again
    /// (Decided, 8 Dec 2026: the nights are consecutive).
    pub(crate) fn count_mountain_night(&mut self) {
        let mountains = self.in_the_mountains();
        for haunt in &mut self.haunts {
            if haunt.state != HauntState::Dormant {
                continue;
            }
            if !mountains {
                haunt.mountain_nights = 0;
                continue;
            }
            haunt.mountain_nights = haunt.mountain_nights.saturating_add(1);
            if haunt.mountain_nights >= MOUNTAIN_NIGHTS_TO_RETURN {
                haunt.mountain_nights = 0;
                haunt.state = HauntState::Reemerged;
            }
        }
    }

    /// When a haunting spirit has come back and no fight is in progress, it
    /// attacks: a fight opens against every spirit that has come back
    /// (combat spec 9.1). For [`World::advance`] to stop the clock on. It
    /// waits while the party is held captive.
    pub(crate) fn haunt_attack(&mut self) -> Option<Vec<Event>> {
        if self.fight.is_some() || self.is_held() {
            return None;
        }
        let first = self
            .haunts
            .iter()
            .find(|h| h.state == HauntState::Reemerged && mob(&h.mob).is_some())?
            .mob
            .clone();
        let (people, fighters, profiles) = self.party_side(2).ok()?;
        let (id, seed) = self.open_fight_seed();
        let mut fight = Fight::new(id, seed, open_field(), fighters);
        fight.ai.profiles = profiles;
        // No ward keeps a haunting spirit away, but the party is ready.
        let warded = self.camp_is_warded();
        if warded {
            for fighter in fight.fighters.values_mut() {
                fighter.ward = WARD_ROUNDS;
            }
        }
        if let Some(def) = mob(&first) {
            fight.ai.defeat.insert(FOES, def.defeat_table());
        }
        let cause = FightCause::Haunt { mob: first };
        self.fight = Some(ActiveFight {
            fight,
            cause: cause.clone(),
            people,
            resume_mode: self.time_mode,
            seconds: 0,
            reported: BTreeSet::new(),
            fates_due: BTreeSet::new(),
            warned: None,
            mobs: BTreeMap::new(),
            haunters: BTreeMap::new(),
            roamed_from: None,
            party_stood: None,
            mobs_stood: Vec::new(),
            live: None,
        });
        self.time_mode = TimeMode::TurnBased;
        let mut events = vec![Event::FightBegan { fight: id, cause }];
        if warded {
            events.push(Event::CampWarded);
        }
        events.extend(self.haunters_join(true));
        Some(events)
    }

    /// Puts the haunting spirits into the fight in progress, on the foes'
    /// side, and marks them come back: when `returned` is set, those that
    /// have already come back (a haunt's own attack), else every quiet one
    /// (new wraiths met). One whose kind is unknown, or with no free cell
    /// left, stays where it is.
    pub(crate) fn haunters_join(&mut self, returned: bool) -> Vec<Event> {
        let want = if returned {
            HauntState::Reemerged
        } else {
            HauntState::Dormant
        };
        let joining: Vec<(u32, MobId)> = self
            .haunts
            .iter()
            .filter(|h| h.state == want)
            .map(|h| (h.spirit, h.mob.clone()))
            .collect();
        let mut events = Vec::new();
        for (spirit, id) in joining {
            let Some(def) = mob(&id) else {
                continue;
            };
            let Some(active) = self.fight.as_ref() else {
                break;
            };
            let Some(cell) = free_foe_cell(&active.fight) else {
                break;
            };
            let key = ActorKey::mob(self.next_mob_uid);
            self.next_mob_uid = self.next_mob_uid.wrapping_add(1);
            let active = self.fight.as_mut().expect("checked");
            let leads = !active.fight.fighters.values().any(|f| f.side == FOES);
            active
                .fight
                .fighters
                .insert(key, Combatant::from_mob(key, FOES, cell, def));
            let mut profile = AiProfile::new(def.archetype(), def.morale, cell);
            profile.leader = leads;
            profile.yields = false;
            active.fight.ai.profiles.insert(key, profile);
            active.mobs.insert(key, id.clone());
            active.haunters.insert(key, spirit);
            if let Some(haunt) = self.haunts.iter_mut().find(|h| h.spirit == spirit) {
                haunt.state = HauntState::Reemerged;
                haunt.mountain_nights = 0;
            }
            events.push(Event::HauntReemerged {
                spirit,
                mob: id,
                fighter: key,
            });
        }
        events
    }
}

/// The free cell on the foes' half of the field nearest their edge, from
/// the middle row outward, for a spirit joining a fight.
fn free_foe_cell(fight: &Fight) -> Option<Cell> {
    let taken: BTreeSet<Cell> = fight.fighters.values().map(|f| f.cell).collect();
    let width = SCENE_WIDTH as i32;
    for x in (width / 2..width - 1).rev() {
        for row in every_row() {
            let cell = Cell::new(x, row);
            if fight.grid.in_bounds(cell) && !taken.contains(&cell) {
                return Some(cell);
            }
        }
    }
    None
}
