//! Animals in fights (combat spec milestone C5, which is Fauna's Mob6):
//! hunting, hostile animals met on the road, what is done with a beaten
//! animal, carcasses and the offence of killing a protected one.
//!
//! A pack or herd fights as one side, led by its first member: the
//! planner's leader and half-down rules (C3c) give it group morale. Its
//! numbers come from its species' [`MobDef`]; how it fights comes from its
//! temperament (AI design 6.1), or, when it is hunted, from the rule that a
//! hunted animal means to get away (combat spec 8).
//!
//! COMBAT: the fighters exist only for the length of a fight. A group that
//! roamed the ground around the party ([`crate::roam`]) leaves it for the
//! fight, so a beast that flees or is left is gone, and the next one met is
//! a new one.

use super::scene::{formation_cell, open_field, ActiveFight, FightCause, FOES, SCENE_WIDTH};
use super::{ActorKey, AiProfile, Combatant, Fate, Fight, Side};
use crate::command::{CommandError, Event};
use crate::ids::PersonId;
use crate::mob::{mob, mobs, Carcass, MobDef, MobId, Offend};
use crate::rng::{derive, roll_chance, roll_range, DOMAIN_ENCOUNTER};
use crate::world::{TimeMode, World};
use crate::MINUTES_PER_HOUR;
use std::collections::{BTreeMap, BTreeSet};

/// Draw fields under [`DOMAIN_ENCOUNTER`]. Never renumber.
const ENCOUNTER_SPECIES: u64 = 1;
const ENCOUNTER_GROUP: u64 = 2;
const HUNT_GROUP: u64 = 3;
const ENCOUNTER_ROLL: u64 = 4;

/// Where the party stands in a hunt: it has stalked to Near of the herd,
/// which stands in the middle of the field. PLACEHOLDER.
const HUNT_PARTY_X: i32 = 3;
const HUNT_PREY_X: i32 = 6;

impl World {
    /// See [`crate::Command::Hunt`].
    pub(crate) fn hunt(
        &mut self,
        id: &MobId,
        count: Option<u8>,
    ) -> Result<Vec<Event>, CommandError> {
        let def = mob(id).ok_or_else(|| CommandError::UnknownMob(id.clone()))?;
        if !def.huntable() {
            return Err(CommandError::NotHuntable(id.clone()));
        }
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        self.begin_mob_fight(FightCause::Hunt { mob: id.clone() }, def, count)
    }

    /// See [`crate::Command::MeetMobs`].
    pub(crate) fn meet_mobs(&mut self, id: &MobId, count: u8) -> Result<Vec<Event>, CommandError> {
        let def = mob(id).ok_or_else(|| CommandError::UnknownMob(id.clone()))?;
        if !def.meetable() {
            return Err(CommandError::NeverAFoe(id.clone()));
        }
        self.begin_mob_fight(FightCause::Encounter { mob: id.clone() }, def, Some(count))
    }

    /// Opens a fight between the party and a group of `def`, of `count`
    /// animals or, when `None`, as many as its group range draws for this
    /// fight. A hunt puts the party within Near of the animals in the middle
    /// of the field, and they have not noticed it yet: they hold for the
    /// first round, the hunter's opening. Otherwise they line up across the
    /// field as people do.
    pub(crate) fn begin_mob_fight(
        &mut self,
        cause: FightCause,
        def: &MobDef,
        count: Option<u8>,
    ) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_some() {
            return Err(CommandError::InFight);
        }
        let hunted = matches!(cause, FightCause::Hunt { .. });
        let (id, seed) = self.open_fight_seed();
        let (fewest, most) = def.group;
        let count = count.unwrap_or_else(|| {
            let draw = derive(seed, DOMAIN_ENCOUNTER, &[HUNT_GROUP]);
            roll_range(draw, u32::from(fewest), u32::from(most)) as u8
        });
        let count = count.clamp(fewest, most);
        let (party_x, prey_x, back) = if hunted {
            (HUNT_PARTY_X, HUNT_PREY_X, 1)
        } else {
            (2, SCENE_WIDTH as i32 - 3, 1)
        };

        let (people, mut fighters, mut profiles) = self.party_side(party_x)?;
        let archetype = if hunted {
            def.hunted_archetype()
        } else {
            def.archetype()
        };
        let mut animals = BTreeMap::new();
        let mut unaware = BTreeSet::new();
        for i in 0..usize::from(count) {
            let key = ActorKey::mob(self.next_mob_uid);
            self.next_mob_uid = self.next_mob_uid.wrapping_add(1);
            let cell = formation_cell(i, prey_x, back);
            fighters.push(Combatant::from_mob(key, FOES, cell, def));
            let mut profile = AiProfile::new(archetype, self.shaken(def.morale), cell);
            // The first of the group leads it: when it falls the rest
            // lose heart (combat spec 8, group morale).
            profile.leader = i == 0;
            profile.yields = false;
            profiles.insert(key, profile);
            animals.insert(key, def.id.clone());
            if hunted {
                unaware.insert(key);
            }
        }
        let mut fight = Fight::new(id, seed, open_field(), fighters);
        fight.ai.profiles = profiles;
        fight.ai.unaware = unaware;
        fight.ai.defeat.insert(FOES, def.defeat_table());
        self.fight = Some(ActiveFight {
            fight,
            cause: cause.clone(),
            people,
            resume_mode: self.time_mode,
            seconds: 0,
            reported: BTreeSet::new(),
            fates_due: BTreeSet::new(),
            warned: None,
            mobs: animals,
            haunters: BTreeMap::new(),
            roamed_from: None,
            party_stood: None,
            mobs_stood: Vec::new(),
            live: None,
        });
        self.time_mode = TimeMode::TurnBased;
        let mut events = vec![Event::FightBegan { fight: id, cause }];
        // Meeting new wraiths brings back every spirit that haunts the
        // player, on their side (combat spec 9.1).
        if def.spirit.is_some() {
            events.extend(self.haunters_join(false));
        }
        Ok(events)
    }

    /// The party lined up at column `party_x` for a fight against animals
    /// or spirits: which person each fighter is, the fighters, and how the
    /// planner plays them. The player leads.
    #[allow(clippy::type_complexity)]
    pub(crate) fn party_side(
        &mut self,
        party_x: i32,
    ) -> Result<
        (
            BTreeMap<ActorKey, PersonId>,
            Vec<Combatant>,
            BTreeMap<ActorKey, AiProfile>,
        ),
        CommandError,
    > {
        let mut people = BTreeMap::new();
        let mut fighters = Vec::new();
        let mut profiles = BTreeMap::new();
        for (i, &person_id) in self.fighting().iter().enumerate() {
            let cell = formation_cell(i, party_x, -1);
            let mut fighter = self.fighter_for(person_id, Side::PARTY, cell)?;
            let key = fighter.key;
            fighter.mount = self.mount_for(person_id);
            let mut profile = self.ai_profile(person_id, cell);
            profile.leader = i == 0;
            profiles.insert(key, profile);
            people.insert(key, person_id);
            fighters.push(fighter);
        }
        Ok((people, fighters, profiles))
    }

    /// The player's choice for a beaten animal: Kill leaves a carcass, and
    /// offends whoever protects its species; Leave lets it limp away.
    pub(crate) fn apply_mob_fate(
        &mut self,
        fighter: ActorKey,
        id: &MobId,
        fate: Fate,
        by: Option<PersonId>,
    ) -> Vec<Event> {
        let spirit = mob(id).is_some_and(|def| def.spirit.is_some());
        match fate {
            // A kryptid's body slain with an ordinary weapon: no carcass,
            // and the spirit survives (Decided, 8 Dec 2026).
            Fate::Kill if spirit => {
                let mut events = vec![Event::KryptidBodySlain {
                    mob: id.clone(),
                    fighter,
                    by,
                }];
                // Its spirit survives and haunts the player (Decided, 8 Dec
                // 2026; combat spec 9.1).
                events.extend(self.start_haunt(
                    id.clone(),
                    super::HauntSource::KryptidBodySlain,
                    Some(fighter),
                ));
                events
            }
            Fate::Kill => {
                let mut events = Vec::new();
                let spoil_hours = mob(id).map_or(24, |d| d.spoil_hours);
                let carcass = self.next_carcass_id;
                self.next_carcass_id = self.next_carcass_id.wrapping_add(1);
                let cell = self.fell_at(fighter);
                self.carcasses.push(Carcass {
                    id: carcass,
                    mob: id.clone(),
                    place: self.party_at,
                    spoils_at: self.absolute_minute()
                        + u64::from(spoil_hours) * u64::from(MINUTES_PER_HOUR),
                    cell,
                    taken: 0,
                });
                events.push(Event::MobKilled {
                    mob: id.clone(),
                    fighter,
                    by,
                    carcass,
                });
                if let Some(def) = mob(id) {
                    for protection in &def.protections {
                        if protection.triggers.contains(&Offend::Kill) {
                            events.push(Event::Offence {
                                mob: id.clone(),
                                trigger: Offend::Kill,
                                by,
                                patron: protection.patron.clone(),
                                standing: protection.standing,
                                place: self.party_at,
                            });
                        }
                    }
                }
                events
            }
            _ => vec![Event::MobSpared {
                mob: id.clone(),
                fighter,
                by,
            }],
        }
    }

    /// The cell of the generated ground `fighter` lies on, or where the party
    /// stands when the fight was on the open field.
    fn fell_at(&self, fighter: ActorKey) -> Option<crate::space::WorldCell> {
        let active = self.fight.as_ref()?;
        let on_ground = active.fight.grid.origin.and_then(|origin| {
            let cell = active.fight.fighter(fighter)?.cell;
            Some(origin.offset(cell.x, cell.y))
        });
        on_ground
            .or(active.party_stood)
            .or(self.off_road.map(|off| off.cell))
    }

    /// Takes away every carcass whose time is up.
    pub(crate) fn spoil_carcasses(&mut self, events: &mut Vec<Event>) {
        let now = self.absolute_minute();
        self.carcasses.retain(|carcass| {
            if carcass.spoils_at > now {
                return true;
            }
            events.push(Event::CarcassSpoiled {
                carcass: carcass.id,
                mob: carcass.mob.clone(),
            });
            false
        });
    }

    /// Whether the party meets something on the road between `from` and
    /// `to` today, with `percent` chance. Drawn from the game seed, the day
    /// and the road like [`World::road_mobs`], never from the world's
    /// running random stream, so it cannot shift any other draw.
    pub(crate) fn road_encounter_roll(&self, from: u64, to: u64, percent: u32) -> bool {
        let day = u64::from(self.date.days_since(crate::Date {
            year: 0,
            day_of_year: 0,
        }));
        let (a, b) = if from <= to { (from, to) } else { (to, from) };
        let draw = derive(
            self.game_seed(),
            DOMAIN_ENCOUNTER,
            &[day, a, b, ENCOUNTER_ROLL],
        );
        roll_chance(draw, percent)
    }

    /// What a road encounter meets: a species and a group size from its
    /// range, both drawn from the game seed, the day and the road (Fauna
    /// 8.4), never from the world's running random stream. The species
    /// comes from the encounter table of the biome the party is walking
    /// through ([`crate::encounter`]), by weight among those about at the
    /// hour; where the road has no biome profile or the biome no table, by
    /// every species' own road weight.
    pub(crate) fn road_mobs(&self, from: u64, to: u64) -> Option<(&'static MobDef, u8)> {
        let day = u64::from(self.date.days_since(crate::Date {
            year: 0,
            day_of_year: 0,
        }));
        let (a, b) = if from <= to { (from, to) } else { (to, from) };
        let fields = [day, a, b];
        let draw = derive(
            self.game_seed(),
            DOMAIN_ENCOUNTER,
            &[&fields[..], &[ENCOUNTER_SPECIES]].concat(),
        );
        let biome = if self.off_road.is_some() {
            self.off_road_biome()
        } else {
            self.journey_biome(
                crate::ids::PlaceId(from as u32),
                crate::ids::PlaceId(to as u32),
            )
        };
        let table = biome.and_then(|biome| crate::encounter::encounter_tables().get(biome));
        let def = match table {
            Some(table) => crate::mob::mob(table.pick(self.hour as u8, draw)?)?,
            None => {
                let total: u64 = mobs().values().map(|d| u64::from(d.road_weight)).sum();
                if total == 0 {
                    return None;
                }
                let mut pick = draw % total;
                mobs().values().find(|d| {
                    let weight = u64::from(d.road_weight);
                    if pick < weight {
                        true
                    } else {
                        pick -= weight;
                        false
                    }
                })?
            }
        };
        let draw = derive(
            self.game_seed(),
            DOMAIN_ENCOUNTER,
            &[&fields[..], &[ENCOUNTER_GROUP]].concat(),
        );
        let count = roll_range(draw, u32::from(def.group.0), u32::from(def.group.1)) as u8;
        Some((def, count))
    }
}
