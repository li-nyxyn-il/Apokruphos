//! Fights in the world (combat spec milestone C2): opening a fight from a
//! trigger, playing its rounds through [`crate::Command::SubmitPlans`], and
//! writing the result back.

use super::{
    pick_fate, plan_side, ActorKey, AiProfile, Archetype, Cell, CombatEvent, Combatant,
    DefeatTable, Fate, Fight, FightGrid, Mount, MountState, Outcome, Plan, Side, SidePlans,
    Standing, Wound, DEFAULT_MORALE, MAX_MORALE,
};
use crate::captivity::CaptorKind;
use crate::character::{Item, ItemType};
use crate::command::{AdvanceKind, CommandError, Event};
use crate::deeds::{Deed, FoeKind};
use crate::faction::{FactionId, RoleId};
use crate::favor::{Beyond, KILL_THE_YIELDED};
use crate::ids::PersonId;
use crate::mob::{mob, MobId, HORSE};
use crate::skills::TENDING_TENTHS;
use crate::units::TravelMode;
use crate::world::{TimeMode, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Game seconds in a round: 6 sub-steps of 1 second (Decided, 8 Dec 2026).
pub const ROUND_SECONDS: u32 = 6;

/// The most rounds [`crate::Command::AutoResolve`] plays in one go: an
/// hour of the clock. PLACEHOLDER.
pub const MAX_AUTO_ROUNDS: u32 = 600;

/// The side the party's foes fight on.
pub const FOES: Side = Side(1);

/// PLACEHOLDER scene: a field this many cells wide and high. The real scene
/// comes from where the fight happens, with the view (combat spec C4).
pub const SCENE_WIDTH: u32 = 12;
pub const SCENE_HEIGHT: u32 = 9;

/// What opened a fight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FightCause {
    /// The player tried to talk to someone too hostile to talk to.
    TooHostileToTalk { person: PersonId },
    /// A dialogue choice ended the conversation in a fight.
    Dialogue { person: PersonId },
    /// The player attacked someone ([`crate::Command::BeginFight`]).
    PlayerAttack { person: PersonId },
    /// The party hunted an animal ([`crate::Command::Hunt`], C5).
    Hunt { mob: MobId },
    /// Hostile animals met the party on the road (C5).
    Encounter { mob: MobId },
    /// Robbers stopped the party and got no payment ([`crate::robbers`]).
    Robbers { person: PersonId },
    /// A spirit haunting the player came back after nights in the
    /// mountains (combat spec 9.1, C8). `mob` is the first of them.
    Haunt { mob: MobId },
}

impl FightCause {
    /// The side that opened the fight. The other side fights in self-defence
    /// (combat spec 9, crimes in fights).
    pub fn opened_by(&self) -> Side {
        match self {
            FightCause::TooHostileToTalk { .. }
            | FightCause::Dialogue { .. }
            | FightCause::Encounter { .. }
            | FightCause::Robbers { .. }
            | FightCause::Haunt { .. } => FOES,
            FightCause::PlayerAttack { .. } | FightCause::Hunt { .. } => Side::PARTY,
        }
    }
}

/// The fight the world is in, with what the world needs to write it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveFight {
    pub fight: Fight,
    pub cause: FightCause,
    /// Which person each fighter is.
    pub people: BTreeMap<ActorKey, PersonId>,
    /// The time mode to go back to when the fight ends.
    pub resume_mode: TimeMode,
    /// Seconds played that have not yet made a whole minute on the clock.
    pub seconds: u32,
    /// Attacker and target pairs already reported as [`Event::Attacked`],
    /// so a fight reports each pair once.
    #[serde(default)]
    pub reported: BTreeSet<(ActorKey, ActorKey)>,
    /// Once the party has won: the fallen foes still waiting for the
    /// player's [`crate::Command::ChooseFate`]. The fight ends when none is
    /// left (C6).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub fates_due: BTreeSet<ActorKey>,
    /// The fallen foe whose killing the player has been warned against
    /// ([`crate::favor`]). Choosing it again kills them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warned: Option<ActorKey>,
    /// Which species each animal fighter is (C5).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mobs: BTreeMap<ActorKey, MobId>,
    /// The spirits in the fight that haunt the player, by fighter, with
    /// the id of their haunt (C8): those that came back to fight, and any
    /// that began to haunt during it. Their records are settled when the
    /// fight ends.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub haunters: BTreeMap<ActorKey, u32>,
    /// The chunk the animals came from, when they roamed the ground around
    /// the party ([`crate::roam`]): it is cleared if the party wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roamed_from: Option<crate::space::ChunkCoord>,
}

impl ActiveFight {
    pub fn person_of(&self, key: ActorKey) -> Option<PersonId> {
        self.people.get(&key).copied()
    }

    /// The species of an animal fighter (C5).
    pub fn mob_of(&self, key: ActorKey) -> Option<&MobId> {
        self.mobs.get(&key)
    }
}

impl World {
    /// Opens a fight between the party and `foes`, and switches the clock
    /// to turn-based until it ends. Returns [`Event::FightBegan`].
    ///
    /// COMBAT: PLACEHOLDER scene. The party lines up on the left of an open
    /// field and the foes on the right; each side's own edge is its way out.
    pub(crate) fn begin_fight(
        &mut self,
        cause: FightCause,
        foes: &[PersonId],
    ) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_some() {
            return Err(CommandError::InFight);
        }
        for &foe in foes {
            self.take_up_arms(foe);
        }
        let party = self.fighting();
        let grid = open_field();
        let mut people = BTreeMap::new();
        let mut fighters = Vec::new();
        let mut profiles = BTreeMap::new();
        for (sides, x, back) in [(&party[..], 2, -1), (foes, SCENE_WIDTH as i32 - 3, 1)] {
            let side = if x == 2 { Side::PARTY } else { FOES };
            for (i, &id) in sides.iter().enumerate() {
                let cell = formation_cell(i, x, back);
                let mut fighter = self.fighter_for(id, side, cell)?;
                let key = fighter.key;
                if side == Side::PARTY {
                    fighter.mount = self.mount_for(id);
                }
                let mut profile = self.ai_profile(id, cell);
                if side == FOES {
                    profile.morale = self.shaken(profile.morale);
                }
                // The player leads the party; the person the fight is with
                // leads the foes.
                profile.leader = i == 0;
                profiles.insert(key, profile);
                people.insert(key, id);
                fighters.push(fighter);
            }
        }
        let (id, seed) = self.open_fight_seed();
        let mut fight = Fight::new(id, seed, grid, fighters);
        fight.ai.profiles = profiles;
        // The foes fight by the defeat table of the one the fight is with.
        if let Some(sheet) = foes
            .first()
            .and_then(|id| self.person(*id))
            .and_then(|p| p.sheet.as_ref())
        {
            let mut table = self.defeat_table(&sheet.primary);
            if foes.iter().any(|id| !self.murders_held_by(*id).is_empty()) {
                table = DefeatTable::vengeful();
            }
            fight.ai.defeat.insert(FOES, table);
        }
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
        });
        self.time_mode = TimeMode::TurnBased;
        Ok(vec![Event::FightBegan { fight: id, cause }])
    }

    /// The person as a fighter: their sheet, or a plain fighter without one,
    /// and the office of Kraiark, which no sheet says.
    pub(crate) fn fighter_for(
        &self,
        id: PersonId,
        side: Side,
        cell: Cell,
    ) -> Result<Combatant, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        let key = ActorKey::person(&person.key);
        let mut fighter = match &person.sheet {
            Some(sheet) => Combatant::from_sheet(key, side, cell, sheet),
            None => Combatant::new(key, side, cell),
        };
        fighter.rites.kraiark = self.is_kraiark(id);
        if person.is_player() {
            fighter.first_round_hit = self.favor.gift(Beyond::Khodos);
            fighter.drain_spared = self.favor.gift(Beyond::Ilys);
        }
        Ok(fighter)
    }

    /// Whether the person holds the Ecumenci's office of Kraiark.
    pub fn is_kraiark(&self, id: PersonId) -> bool {
        self.has_role(id, &FactionId::ECUMENCI, &RoleId::new(RoleId::KRAIARK))
    }

    /// The horse `id` rides into a fight on (C7): their own, while the party
    /// travels on horseback. Someone without a living horse fights on foot.
    /// Only the dev menu can have a party ride that has too few.
    pub(crate) fn mount_for(&self, id: PersonId) -> Option<Mount> {
        if self.travel_mode != TravelMode::Horse {
            return None;
        }
        let horse = &self.animals[self.horse_of(id)?];
        Some(Mount::new(mob(&horse.mob)?, &horse.condition))
    }

    /// Where in [`World::animals`] the horse `id` rides is: the first living
    /// one they own.
    fn horse_of(&self, id: PersonId) -> Option<usize> {
        self.animals.iter().position(|animal| {
            animal.owner == id && animal.mob.as_str() == HORSE && !animal.condition.dead
        })
    }

    /// The party as it goes into a fight: the player first, then the living
    /// members in the order of the people table.
    pub(crate) fn party_members(&self) -> Vec<PersonId> {
        let mut party: Vec<PersonId> = self.player_id().into_iter().collect();
        for (index, person) in self.people.iter().enumerate() {
            let id = PersonId(index as u32);
            if person.in_party && !person.dead && !party.contains(&id) {
                party.push(id);
            }
        }
        party
    }

    /// How the planner plays a person (AI design 6.1): a bandit is a
    /// Raider, a holder of a `guard` role a Guard, anyone else a Brawler.
    /// Morale starts at willpower, up to 100. Whether they may yield comes
    /// from their primary faction, or the nearest faction above it that
    /// says (Decided: surrender is set per faction); yes when none does.
    ///
    /// COMBAT: PROPOSED links, and friendliness does not raise aggression
    /// yet (C3b).
    /// Moves a fight that has just begun onto the generated ground around
    /// the party, when the party is dropped in (Pixel Vista step 52). The
    /// field keeps its size; [`FightGrid::from_ground`] reads it from the
    /// bubble's chunks, placed so the party's leader stands on the party's
    /// own cell, where the open field would have put them. Every fighter
    /// then takes the free walkable cell nearest where it would stand: the
    /// party by the usual formation, a foe where it stands in the bubble if
    /// that is on the field, else by the formation. A new post goes to each
    /// fighter's planner.
    ///
    /// Only a fight that has played no round and is still on the open field
    /// moves; returns whether it moved. Nothing moves when the party's cell
    /// cannot be stood on or the field has too few free cells, so the fight
    /// stays on the open field. ASSUMPTION: the field faces east, party
    /// west, foes east, as the open field does.
    pub fn lay_fight_on_ground(&mut self, bubble: &crate::bubble::Bubble) -> bool {
        let Some(active) = self.fight.as_ref() else {
            return false;
        };
        if active.fight.round != 1 || active.fight.grid.origin.is_some() {
            return false;
        }
        let lead = formation_cell(0, 2, -1);
        let origin = crate::space::WorldCell::new(bubble.party.x - lead.x, bubble.party.y - lead.y);
        let chunks: Vec<_> = bubble.chunks.values().cloned().collect();
        let grid = FightGrid::from_ground(origin, SCENE_WIDTH, SCENE_HEIGHT, &chunks);
        if !grid.walkable(lead) {
            return false;
        }
        let local = |cell: crate::space::WorldCell| Cell::new(cell.x - origin.x, cell.y - origin.y);
        let on_field = |cell: Cell| {
            (0..SCENE_WIDTH as i32).contains(&cell.x) && (0..SCENE_HEIGHT as i32).contains(&cell.y)
        };
        let stands: BTreeMap<PersonId, Cell> = bubble
            .people
            .iter()
            .map(|&(id, cell)| (id, local(cell)))
            .filter(|&(_, cell)| on_field(cell))
            .collect();
        // Party first, in formation order, so the leader keeps the party's
        // cell; then the foes, in formation order.
        let mut order: Vec<(Side, Cell, ActorKey)> = active
            .fight
            .fighters
            .values()
            .map(|f| (f.side, f.cell, f.key))
            .collect();
        order.sort_by_key(|&(side, cell, _)| {
            (
                side != Side::PARTY,
                cell != lead,
                (cell.x - lead.x).abs(),
                cell.y,
            )
        });
        let free: Vec<Cell> = (0..SCENE_HEIGHT as i32)
            .flat_map(|y| (0..SCENE_WIDTH as i32).map(move |x| Cell::new(x, y)))
            .filter(|&cell| grid.walkable(cell))
            .collect();
        if free.len() < order.len() {
            return false;
        }
        let mut taken = BTreeSet::new();
        let mut placed = Vec::new();
        for (side, cell, key) in order {
            let want = if side == Side::PARTY {
                cell
            } else {
                active
                    .people
                    .get(&key)
                    .and_then(|id| stands.get(id))
                    .copied()
                    .unwrap_or(cell)
            };
            let Some(&at) = free
                .iter()
                .filter(|c| !taken.contains(*c))
                .min_by_key(|c| ((c.x - want.x).abs() + (c.y - want.y).abs(), c.y, c.x))
            else {
                return false;
            };
            taken.insert(at);
            placed.push((key, at));
        }
        let active = self.fight.as_mut().expect("checked above");
        active.fight.grid = grid;
        for (key, at) in placed {
            if let Some(fighter) = active.fight.fighters.get_mut(&key) {
                fighter.cell = at;
            }
            if let Some(profile) = active.fight.ai.profiles.get_mut(&key) {
                profile.post = at;
            }
        }
        true
    }

    /// A foe's morale with what Demios's gift takes off it.
    pub(super) fn shaken(&self, morale: i32) -> i32 {
        (morale - self.favor.gift(Beyond::Demios) as i32).max(1)
    }

    pub(super) fn ai_profile(&self, id: PersonId, post: Cell) -> AiProfile {
        let Some(sheet) = self.person(id).and_then(|p| p.sheet.as_ref()) else {
            return AiProfile::new(Archetype::Brawler, DEFAULT_MORALE, post);
        };
        let guard = RoleId::new("guard");
        let archetype = if sheet.primary == FactionId::BANDIT {
            Archetype::Raider
        } else if std::iter::once(&sheet.primary)
            .chain(&sheet.secondary)
            .any(|faction| self.has_role(id, faction, &guard))
        {
            Archetype::Guard
        } else {
            Archetype::Brawler
        };
        let morale = (sheet.willpower().min(MAX_MORALE as u32)) as i32;
        let morale = (morale - self.robbers_fear(archetype)).max(1);
        let mut profile = AiProfile::new(archetype, morale, post);
        profile.yields = self.surrenders(&sheet.primary);
        profile
    }

    /// Whether members of `faction` may yield in a fight: its own
    /// `surrender`, else its parent's, and so on up. Yes when none says.
    fn surrenders(&self, faction: &FactionId) -> bool {
        let mut at = self.faction(faction);
        // The parent chains are checked for loops when the data loads; the
        // bound is only a guard.
        for _ in 0..64 {
            let Some(f) = at else {
                break;
            };
            if let Some(answer) = f.surrender {
                return answer;
            }
            at = f.parent.as_ref().and_then(|p| self.faction(p));
        }
        true
    }

    /// What members of `faction` do with those they beat: its own defeat
    /// table, else its parent's, and so on up; [`DefeatTable::default`]
    /// when none has one (combat spec 7).
    pub fn defeat_table(&self, faction: &FactionId) -> DefeatTable {
        let mut at = self.faction(faction);
        // The parent chains are checked for loops when the data loads; the
        // bound is only a guard.
        for _ in 0..64 {
            let Some(f) = at else {
                break;
            };
            if let Some(table) = &f.defeat {
                return table.clone();
            }
            at = f.parent.as_ref().and_then(|p| self.faction(p));
        }
        DefeatTable::default()
    }

    /// See [`crate::Command::SubmitPlans`].
    pub(crate) fn submit_plans(
        &mut self,
        plans: BTreeMap<ActorKey, Plan>,
    ) -> Result<Vec<Event>, CommandError> {
        let active = self.fight.as_ref().ok_or(CommandError::NoFight)?;
        for key in plans.keys() {
            let side = active.fight.fighter(*key).map(|f| f.side);
            if side != Some(Side::PARTY) {
                return Err(CommandError::NotYourFighter(*key));
            }
        }
        self.play_round(plans, SidePlans::default())
    }

    /// Plays a round: the party's `plans`, with `party_planned` when the
    /// planner made them, and every other side planned by [`plan_side`]
    /// from the fight as it stands, before the party's plans are looked at.
    fn play_round(
        &mut self,
        plans: BTreeMap<ActorKey, Plan>,
        party_planned: SidePlans,
    ) -> Result<Vec<Event>, CommandError> {
        let daylight = self.is_daylight();
        let active = self.fight.as_mut().ok_or(CommandError::NoFight)?;
        active.fight.ai.daylight = daylight;
        let active = &*active;
        let sides: BTreeSet<Side> = active
            .fight
            .fighters
            .values()
            .filter(|f| f.is_up() && f.side != Side::PARTY)
            .map(|f| f.side)
            .collect();
        let mut planned: Vec<SidePlans> = sides
            .into_iter()
            .map(|side| plan_side(&active.fight, side))
            .collect();
        planned.push(party_planned);
        let mut all = BTreeMap::new();
        let mut reasons = BTreeMap::new();
        for side in &planned {
            all.extend(side.orders());
            reasons.extend(side.reasons());
        }
        all.extend(plans);

        let mut active = self.fight.take().expect("checked");
        let before = active.fight.clone();
        let combat = match active.fight.resolve_round(&all) {
            Ok(combat) => combat,
            Err(error) => {
                self.fight = Some(active);
                return Err(CommandError::BadPlan(error));
            }
        };
        for side in &planned {
            active.fight.ai.apply(side);
        }
        let mut ai = std::mem::take(&mut active.fight.ai);
        ai.observe(&before, &active.fight, &combat);
        active.fight.ai = ai;
        let round = active.fight.round - 1;
        let mut events = Vec::new();
        let mut crimes = Vec::new();
        for event in &combat {
            if let CombatEvent::AttackResolved {
                attacker, target, ..
            } = event
            {
                if !active.reported.insert((*attacker, *target)) {
                    continue;
                }
                let (Some(by), Some(victim)) =
                    (active.person_of(*attacker), active.person_of(*target))
                else {
                    continue;
                };
                crimes.push((by, victim, active.fight.fighter(*attacker).map(|f| f.side)));
            }
        }
        let rites: Vec<CombatEvent> = combat
            .iter()
            .filter(|e| matches!(e, CombatEvent::RiteResolved { .. }))
            .cloned()
            .collect();
        events.push(Event::FightRound {
            round,
            events: combat,
            reasons,
        });
        let opened_by = active.cause.opened_by();
        let outcome = active.fight.outcome;
        active.seconds += ROUND_SECONDS;
        let minutes = active.seconds / 60;
        active.seconds %= 60;
        self.fight = Some(active);

        events.extend(self.haunts_from_wrong_rites(&rites));
        events.extend(self.rites_in_earnest(&rites));
        for (by, victim, side) in crimes {
            events.push(Event::Attacked {
                person: victim,
                by: Some(by),
            });
            if self.justified(victim, side, opened_by) {
                continue;
            }
            events.extend(self.combat_crime("assault", victim, Some(by)));
        }
        if minutes > 0 {
            events.extend(self.advance(minutes, AdvanceKind::Spend).events);
        }
        if let Some(outcome) = outcome {
            events.extend(self.settle(outcome));
        }
        Ok(events)
    }

    /// The fight is decided: the winner deals with the fallen (combat spec
    /// 7). When the party has won, the fight waits for the player to choose
    /// each fallen foe's fate; when another side has, it draws them from its
    /// defeat table at once. With nobody left standing, nobody chooses.
    fn settle(&mut self, outcome: Outcome) -> Vec<Event> {
        let player = self.player_id();
        let Some(active) = self.fight.as_mut() else {
            return Vec::new();
        };
        let Outcome::Won(winner) = outcome else {
            return self.end_fight(outcome);
        };
        let fallen: Vec<ActorKey> = active
            .fight
            .fighters
            .values()
            .filter(|f| f.side != winner)
            .filter(|f| matches!(f.standing, Standing::Downed | Standing::Yielded))
            .filter(|f| active.people.contains_key(&f.key) || active.mobs.contains_key(&f.key))
            // A spirit that haunts the player is not dealt with by a fate:
            // its haunt is settled when the fight ends (C8).
            .filter(|f| !active.haunters.contains_key(&f.key))
            .map(|f| f.key)
            .collect();
        if winner == Side::PARTY {
            // A banished spirit is ended: no fate is chosen for it (C7).
            let mut events = Vec::new();
            let by = player;
            let fallen: Vec<ActorKey> = fallen
                .into_iter()
                .filter(|key| {
                    let banished = active.fight.fighter(*key).is_some_and(|f| f.banished);
                    if banished {
                        if let Some(mob) = active.mob_of(*key) {
                            events.push(Event::SpiritBanished {
                                mob: mob.clone(),
                                fighter: *key,
                                by,
                            });
                        }
                    }
                    !banished
                })
                .collect();
            if fallen.is_empty() {
                events.extend(self.end_fight(outcome));
                return events;
            }
            active.fates_due = fallen.iter().copied().collect();
            events.push(Event::FatesDue { fighters: fallen });
            return events;
        }
        let active = self.fight.as_ref().expect("checked");
        let table = active.fight.ai.defeat_table(winner);
        let by = winner_person(active, winner);
        // The law takes whoever it wants, and only them.
        let captor = self.captor_kind(by);
        let sentence = self
            .sentence_at(self.party_at)
            .filter(|_| captor == CaptorKind::Law);
        let draw = |key: ActorKey, person: PersonId, taken: Option<bool>| {
            let mut rule = table.rule(Some(person) == player).clone();
            // Guards who want nobody kill nobody.
            if self.perilous_roads && (captor != CaptorKind::Law || sentence.is_some()) {
                rule = rule.on_perilous_roads(captor);
            }
            // Yielding to a family saves whoever does it ([`crate::vengeance`]).
            let yielded = active.fight.fighter(key).map(|f| f.standing) == Some(Standing::Yielded);
            if self.is_essential(person) || (yielded && captor == CaptorKind::Family) {
                rule = rule.without(Fate::Kill);
            }
            match taken {
                Some(true) => return Fate::Capture,
                Some(false) => rule = rule.without(Fate::Capture),
                None if captor != CaptorKind::Law => {}
                None if sentence.is_some() => {
                    rule.default = Fate::Capture;
                    return match pick_fate(&active.fight, key, &rule) {
                        Fate::Kill if self.perilous_roads => Fate::Kill,
                        _ => Fate::Capture,
                    };
                }
                None => rule = rule.without(Fate::Capture),
            }
            pick_fate(&active.fight, key, &rule)
        };
        let people: Vec<(ActorKey, PersonId)> = fallen
            .iter()
            .map(|key| (*key, active.person_of(*key).expect("fallen are people")))
            .collect();
        // The player's fate is drawn first. Whoever takes the player takes
        // every fallen companion, and nobody takes a companion alone.
        let players = people
            .iter()
            .find(|(_, person)| Some(*person) == player)
            .map(|(key, person)| draw(*key, *person, None));
        let taken = players == Some(Fate::Capture);
        let picks: Vec<(PersonId, Fate)> = people
            .iter()
            .map(|(key, person)| {
                let in_party = active
                    .fight
                    .fighter(*key)
                    .is_some_and(|f| f.side == Side::PARTY);
                let fate = match players {
                    Some(fate) if Some(*person) == player => fate,
                    _ => draw(*key, *person, in_party.then_some(taken)),
                };
                (*person, fate)
            })
            .collect();
        let with: Vec<PersonId> = picks
            .iter()
            .filter(|(person, fate)| *fate == Fate::Capture && Some(*person) != player)
            .map(|(person, _)| *person)
            .filter(|person| self.person(*person).is_some_and(|p| p.in_party))
            .collect();
        let mut events = Vec::new();
        for (person, fate) in picks {
            events.extend(self.apply_fate(person, fate, by, winner));
        }
        events.extend(self.end_fight(outcome));
        if taken {
            events.extend(self.hold(captor, by, with, sentence));
        }
        events
    }

    /// See [`crate::Command::ChooseFate`].
    pub(crate) fn choose_fate(
        &mut self,
        fighter: ActorKey,
        fate: Fate,
    ) -> Result<Vec<Event>, CommandError> {
        let by = self.player_id();
        let active = self.fight.as_ref().ok_or(CommandError::NoFight)?;
        if !active.fates_due.contains(&fighter) {
            return Err(CommandError::NoFateDue(fighter));
        }
        if fate == Fate::Haunt {
            return Err(CommandError::HauntIsNotAChoice);
        }
        let mob = active.mob_of(fighter).cloned();
        let person = active.person_of(fighter);
        // Killing someone who yielded is a grave act: the first time it is
        // chosen only warns, and the second does it.
        let yielded = active.fight.fighter(fighter).map(|f| f.standing) == Some(Standing::Yielded);
        let grave = fate == Fate::Kill && yielded && mob.is_none();
        if grave && active.warned != Some(fighter) {
            if let Some(active) = self.fight.as_mut() {
                active.warned = Some(fighter);
            }
            return Ok(vec![Event::GraveActWarned {
                act: KILL_THE_YIELDED.to_string(),
            }]);
        }
        let mut events = match mob {
            Some(mob) => {
                if !matches!(fate, Fate::Kill | Fate::Leave) {
                    return Err(CommandError::FateNotForAnimals(fate));
                }
                self.apply_mob_fate(fighter, &mob, fate, by)
            }
            None => {
                let person = person.expect("fates are due for people");
                if fate == Fate::Kill && self.is_essential(person) {
                    return Err(CommandError::Essential(person));
                }
                let guard = match fate {
                    Fate::Capture => Some(self.can_take_captive(person)?),
                    _ => None,
                };
                let began_it = active.cause.opened_by() != Side::PARTY;
                let events = self.apply_fate(person, fate, by, Side::PARTY);
                if let Some(guard) = guard {
                    self.bind(person, guard, began_it);
                }
                events
            }
        };
        if grave {
            events.extend(self.offend(KILL_THE_YIELDED)?);
        }
        if let Some(active) = self.fight.as_mut() {
            active.fates_due.remove(&fighter);
            active.warned = None;
        }
        let active = self.fight.as_ref().expect("checked");
        if active.fates_due.is_empty() {
            let outcome = active.fight.outcome.expect("fates come after the end");
            events.extend(self.end_fight(outcome));
        }
        Ok(events)
    }

    /// Does `fate` to `person`, at the hands of `by` on the winning side
    /// `winner`, and records any crime: killing is murder and robbing is
    /// theft when the player does it, except that killing someone whose side
    /// opened the fight is self-defence, and harming a bandit is no crime
    /// (Decided, 8 Dec 2026).
    pub(crate) fn apply_fate(
        &mut self,
        person: PersonId,
        fate: Fate,
        by: Option<PersonId>,
        winner: Side,
    ) -> Vec<Event> {
        let opened_by = self
            .fight
            .as_ref()
            .map(|a| a.cause.opened_by())
            .unwrap_or(winner);
        let mut events = Vec::new();
        match fate {
            Fate::Kill => {
                let is_player = Some(person) == self.player_id();
                if is_player {
                    self.fallen = Some(self.how_the_pylgrym_fell(by, winner));
                }
                if is_player {
                    // They stay the party's: their death ends the telling
                    // ([`crate::ending`]).
                    self.people[person.index()].dead = true;
                    self.people[person.index()].died_on = Some(self.date);
                    events.push(Event::Killed { person, by });
                } else {
                    let a_crime = !self.justified(person, Some(winner), opened_by);
                    events.extend(self.die(person, by, a_crime));
                }
            }
            Fate::Rob => {
                let mut copper = 0;
                let mut loot = Vec::new();
                if let Some(sheet) = self.people[person.index()].sheet.as_mut() {
                    copper = sheet.purse();
                    loot.extend(
                        ItemType::COINS.map(|coin| Item::supply(coin, sheet.take(coin, u32::MAX))),
                    );
                    // Worn gear is not in the pack, and food and water are
                    // left, so nobody is robbed to death.
                    let (goods, kept) = std::mem::take(&mut sheet.inventory)
                        .into_iter()
                        .partition(|item| item.item_type == ItemType::Goods && !item.story);
                    sheet.inventory = kept;
                    loot.extend::<Vec<Item>>(goods);
                }
                let goods = loot
                    .iter()
                    .filter(|item| item.item_type == ItemType::Goods)
                    .map(|item| (item.name.clone(), item.count))
                    .collect();
                let horses = self.lead_off_horses(person, by);
                if let Some(sheet) = by
                    .and_then(|by| self.people.get_mut(by.index()))
                    .and_then(|p| p.sheet.as_mut())
                {
                    for item in loot {
                        sheet.carry(item);
                    }
                }
                events.push(Event::Robbed {
                    person,
                    by,
                    copper,
                    goods,
                    horses,
                });
                if !self.justified(person, None, opened_by) {
                    events.extend(self.combat_crime("theft", person, by));
                }
            }
            Fate::Capture => events.push(Event::Captured { person, by }),
            Fate::Leave => events.push(Event::Spared { person, by }),
            // A spirit won: the player is left alive, and the spirit
            // follows (combat spec 9.1). Anyone else is only left.
            Fate::Haunt => {
                events.push(Event::Spared { person, by });
                if Some(person) == self.player_id() {
                    if let Some((key, mob)) = self.haunting_winner(winner) {
                        events.extend(self.start_haunt(
                            mob,
                            super::HauntSource::WraithDefeat,
                            Some(key),
                        ));
                    }
                }
            }
        }
        events
    }

    /// A robber leads off the living horses `person` owns, all but the one
    /// they ride. Returns their names.
    fn lead_off_horses(&mut self, person: PersonId, by: Option<PersonId>) -> Vec<String> {
        let ridden = self.horse_of(person).map(|i| self.animals[i].name.clone());
        let taken: Vec<String> = self
            .animals
            .iter()
            .filter(|a| a.owner == person && a.mob.as_str() == HORSE && !a.condition.dead)
            .filter(|a| Some(&a.name) != ridden.as_ref())
            .map(|a| a.name.clone())
            .collect();
        match by {
            Some(by) => {
                for animal in &mut self.animals {
                    if taken.contains(&animal.name) {
                        animal.owner = by;
                    }
                }
            }
            None => self.animals.retain(|a| !taken.contains(&a.name)),
        }
        taken
    }

    /// See [`crate::Command::AutoResolve`]. The planner plays the party
    /// too, the same as any other side (AI design 8.6).
    pub(crate) fn auto_resolve(&mut self) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_none() {
            return Err(CommandError::NoFight);
        }
        let mut events = Vec::new();
        for _ in 0..MAX_AUTO_ROUNDS {
            let daylight = self.is_daylight();
            let Some(active) = self.fight.as_mut().filter(|a| a.fight.outcome.is_none()) else {
                break;
            };
            active.fight.ai.daylight = daylight;
            let planned = plan_side(&active.fight, Side::PARTY);
            events.extend(self.play_round(planned.orders(), planned)?);
        }
        Ok(events)
    }

    /// True when harming `victim` is no crime (Decided, 8 Dec 2026):
    /// fighting back against the side that opened the fight, or harming a
    /// bandit.
    fn justified(&self, victim: PersonId, attacker_side: Option<Side>, opened_by: Side) -> bool {
        if attacker_side.is_some_and(|side| side != opened_by) {
            return true;
        }
        self.person(victim)
            .and_then(|p| p.sheet.as_ref())
            .is_some_and(|sheet| sheet.primary == FactionId::BANDIT)
    }

    /// Writes the fight back to the sheets and goes back to the earlier
    /// time mode. Everyone still living keeps the wounds the fight gave
    /// them, and a Downed fighter gets up at 1 health, whichever side won
    /// (combat spec 7).
    fn end_fight(&mut self, outcome: Outcome) -> Vec<Event> {
        let Some(active) = self.fight.take() else {
            return Vec::new();
        };
        for (key, id) in &active.people {
            let Some(fighter) = active.fight.fighter(*key) else {
                continue;
            };
            let Some(sheet) = self
                .people
                .get_mut(id.index())
                .filter(|p| !p.dead)
                .and_then(|p| p.sheet.as_mut())
            else {
                continue;
            };
            for severity in &fighter.wounds {
                let wound = Wound::new(*severity, sheet.resilience);
                sheet.wounds.push(wound);
            }
            // Equipment health is counted in the fight's health but is not
            // stored on the sheet, so only what was lost below it comes off.
            let bonus = sheet.effective_health() - sheet.health;
            let after = fighter.health.saturating_sub(bonus);
            let after = after.min(sheet.max_health());
            sheet.health = if fighter.standing == Standing::Downed {
                after.max(1)
            } else {
                after
            };
            sheet.fatigue = fighter.fatigue;
            // Resilience a spirit drained stays drained (combat spec 9:
            // lost resilience is saved state). One drained to nothing gets
            // up with 1, as a Downed fighter does with health. A night's rest
            // restores it.
            sheet.resilience = fighter.resilience.max(1).min(sheet.resilience);
        }
        self.gate_fight_over(&outcome);
        self.robbers_fight_over(&outcome);
        let mut events = Vec::new();
        events.extend(self.write_back_horses(&active));
        events.extend(self.settle_haunters(&active));
        self.time_mode = active.resume_mode;
        if let (Outcome::Won(Side::PARTY), Some(chunk)) = (&outcome, active.roamed_from) {
            self.cleared
                .insert(chunk, crate::roam::day_number(self.date));
        }
        let won = outcome == Outcome::Won(Side::PARTY);
        self.feel_fight(won);
        if !won {
            self.lose_captives(&mut events);
        }
        events.push(Event::FightEnded {
            fight: active.fight.id,
            outcome,
        });
        events.extend(self.foes_faced(&active, won));
        if won {
            let foes: Vec<(PersonId, Archetype)> = active
                .people
                .iter()
                .filter(|(key, _)| {
                    let side = active.fight.fighter(**key).map(|f| f.side);
                    side.is_some_and(|side| side != Side::PARTY)
                })
                .filter_map(|(key, id)| Some((*id, active.fight.ai.profiles.get(key)?.archetype)))
                .collect();
            events.extend(self.tales_of_fight(&foes));
            if crate::cares::took_courage(&active.fight) {
                events.push(Event::ActShown {
                    done: crate::cares::Act::Courage.into(),
                });
            }
        }
        events
    }

    /// The kinds of foe the party came through a fight with, each a deed the
    /// first time ([`crate::deeds`]): for everyone in it when the party won,
    /// and otherwise for those who got away.
    fn foes_faced(&mut self, active: &ActiveFight, won: bool) -> Vec<Event> {
        let mut through = Vec::new();
        let mut kinds = BTreeSet::new();
        for (key, fighter) in &active.fight.fighters {
            if fighter.side == Side::PARTY {
                if won || fighter.standing == Standing::Fled {
                    through.extend(active.person_of(*key));
                }
            } else if let Some(mob) = active.mob_of(*key) {
                kinds.insert(FoeKind::Mob(mob.clone()));
            } else if let Some(profile) = active.fight.ai.profiles.get(key) {
                kinds.insert(FoeKind::Person(profile.archetype));
            }
        }
        // Those who hung back came through it too.
        if won {
            let hung_back = self.going();
            through.extend(hung_back.iter().filter(|id| {
                self.people[id.index()].noncombatant && !active.people.values().any(|p| p == *id)
            }));
        }
        kinds
            .into_iter()
            .filter_map(|kind| self.do_deed(&through, Deed::Foe(kind), 1))
            .collect()
    }

    /// Writes each party horse back from the fight (C7): its health,
    /// fatigue, resilience and new wounds. A horse that bolted or was led
    /// off comes back after. A killed one is dead, and a party that was
    /// riding goes on foot (combat spec 9), unless it has a horse to spare.
    fn write_back_horses(&mut self, active: &ActiveFight) -> Vec<Event> {
        let mut events = Vec::new();
        for (key, id) in &active.people {
            let Some(mount) = active.fight.fighter(*key).and_then(|f| f.mount.as_ref()) else {
                continue;
            };
            let Some(horse) = self.horse_of(*id) else {
                continue;
            };
            let animal = &mut self.animals[horse];
            let horse = &mut animal.condition;
            let resilience = horse.resilience;
            for severity in &mount.wounds {
                horse.wounds.push(Wound::new(*severity, resilience));
            }
            horse.fatigue = mount.fatigue;
            horse.resilience = mount.resilience.max(1).min(resilience);
            if mount.state == MountState::Killed {
                horse.dead = true;
                horse.health = 0;
                events.push(Event::HorseKilled {
                    rider: *id,
                    name: animal.name.clone(),
                });
            } else {
                horse.health = mount.health.max(1).min(mount.max_health);
            }
        }
        for (key, id) in &active.people {
            let ours = active.fight.fighter(*key).map(|f| f.side) == Some(Side::PARTY);
            if ours && self.people.get(id.index()).is_some_and(|p| p.dead) {
                self.keep_animals_of(*id, false);
            }
        }
        events.extend(self.settle_animals());
        events
    }
}

/// PLACEHOLDER scene: an open field whose left and right edges are ways
/// out.
pub(crate) fn open_field() -> FightGrid {
    let mut grid = FightGrid::open(SCENE_WIDTH, SCENE_HEIGHT);
    for y in 0..SCENE_HEIGHT as i32 {
        grid.exits.insert(Cell::new(0, y));
        grid.exits.insert(Cell::new(SCENE_WIDTH as i32 - 1, y));
    }
    grid
}

/// The cell of the `i`-th fighter in a formation that starts at column `x`:
/// the first column takes the even rows from the middle outward (4, 2, 6,
/// 0, 8), the next column `back` from it the odd rows (3, 5, 1, 7), and so
/// on alternating, each column further back towards the side's own edge. Once
/// the field behind is full it fills forward of `x`. Every cell is on the
/// field, whatever the count; past a full field (more fighters than cells)
/// the rest stand on the middle of column `x`.
pub(crate) fn formation_cell(i: usize, x: i32, back: i32) -> Cell {
    let width = SCENE_WIDTH as i32;
    let behind = (0..)
        .map(|n| x + back * n)
        .take_while(|c| (0..width).contains(c));
    let ahead = (1..)
        .map(|n| x - back * n)
        .take_while(|c| (0..width).contains(c));
    let mut rest = i;
    for column in behind.chain(ahead) {
        let rows = rows_of_parity((column - x).rem_euclid(2) == 1);
        if let Some(&row) = rows.get(rest) {
            return Cell::new(column, row);
        }
        rest -= rows.len();
    }
    Cell::new(x, SCENE_HEIGHT as i32 / 2)
}

/// The rows of the field from the middle outward, the even steps from the
/// middle (`odd == false`: 4, 2, 6, 0, 8) or the odd ones (3, 5, 1, 7).
fn rows_of_parity(odd: bool) -> Vec<i32> {
    every_row()
        .into_iter()
        .filter(|row| (row - SCENE_HEIGHT as i32 / 2).rem_euclid(2) == i32::from(odd))
        .collect()
}

/// Every row of the field, from the middle outward: 4, 3, 5, 2, 6, 1, 7, 0,
/// 8 on a field nine high.
pub(crate) fn every_row() -> Vec<i32> {
    let height = SCENE_HEIGHT as i32;
    let middle = height / 2;
    let mut rows = vec![middle];
    for step in 1..=height {
        for row in [middle - step, middle + step] {
            if (0..height).contains(&row) {
                rows.push(row);
            }
        }
    }
    rows
}

impl World {
    /// Takes `days` off every open wound, of those in `only` when that is
    /// given, and closes those that reach 0 (combat spec 7).
    /// Each midnight takes a day off everyone's; a night at an inn or a
    /// residence takes one more off those who had a bed. PLACEHOLDER rest rule.
    pub(crate) fn heal_wounds(
        &mut self,
        days: u32,
        only: Option<&[PersonId]>,
        events: &mut Vec<Event>,
    ) {
        let left_out = |id: PersonId| only.is_some_and(|only| !only.contains(&id));
        // Whoever tends best tends the whole party, horses too.
        let tending = self.party_tending() * TENDING_TENTHS;
        // The Grymsiere's gift, in percent, is the player's own.
        let blood = self.favor.gift(Beyond::Grymsiere);
        for (index, person) in self.people.iter_mut().enumerate() {
            if person.dead || left_out(PersonId(index as u32)) {
                continue;
            }
            let mut tended = if person.in_party { tending } else { 0 };
            if person.is_player() {
                tended += blood / 10;
            }
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            sheet.wounds.retain_mut(|wound| {
                if wound.heal(days, tended) {
                    return true;
                }
                events.push(Event::WoundHealed {
                    person: PersonId(index as u32),
                    severity: wound.severity,
                });
                false
            });
        }
        // Animals heal the same way (C7), and rest while they do.
        for animal in &mut self.animals {
            let owner = self.people.get(animal.owner.index());
            if left_out(animal.owner) {
                continue;
            }
            let tended = if owner.is_some_and(|p| p.in_party) {
                tending
            } else {
                0
            };
            if let Some(def) = mob(&animal.mob) {
                animal.condition.rest(def, days, tended);
            }
        }
    }
}

/// Who on side `winner` deals with the fallen: its leader if on their feet,
/// else the first of it on their feet, else its leader anyway.
pub(crate) fn winner_person(active: &ActiveFight, winner: Side) -> Option<PersonId> {
    let fight = &active.fight;
    let leader = fight.ai.leader_of(fight, winner);
    let up = fight
        .fighters
        .values()
        .filter(|f| f.side == winner && f.is_up())
        .map(|f| f.key);
    leader
        .filter(|key| fight.fighter(*key).is_some_and(|f| f.is_up()))
        .or_else(|| up.clone().next())
        .or(leader)
        .and_then(|key| active.person_of(key))
}

#[cfg(test)]
mod formation_tests {
    use super::*;

    #[test]
    fn the_first_five_keep_the_old_line() {
        let rows: Vec<i32> = (0..5).map(|i| formation_cell(i, 2, -1).y).collect();
        assert_eq!(rows, vec![4, 2, 6, 0, 8]);
        assert!((0..5).all(|i| formation_cell(i, 2, -1).x == 2));
    }

    #[test]
    fn a_crowd_stays_on_the_field_and_never_shares_a_cell() {
        let grid = open_field();
        for (x, back) in [(2, -1), (SCENE_WIDTH as i32 - 3, 1), (6, 1)] {
            let cells: Vec<Cell> = (0..30).map(|i| formation_cell(i, x, back)).collect();
            assert!(cells.iter().all(|&c| grid.in_bounds(c)), "{cells:?}");
            let unique: BTreeSet<Cell> = cells.iter().copied().collect();
            assert_eq!(unique.len(), cells.len());
        }
    }
}
