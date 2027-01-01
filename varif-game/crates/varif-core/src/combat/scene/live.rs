//! A fight in real time as the world has it: where everyone stands when it
//! begins, each stretch of it, and calling off a chase.

use super::super::live::{
    rules, Footing, Hand, Live, Reach, Spot, Tell, Way, CELL, TICKS_PER_SECOND,
};
use super::*;
use crate::arms::HANDS;
use crate::character::EquipSlot;
use crate::trade::trade_book;
use crate::Command;

/// Where the party's people stay near the player from the start of a fight,
/// and where foes count as standing on the ground of it. In cells.
const NEAR_PLAYER: i64 = 12;
const ON_THE_GROUND: i64 = 40;
/// How far off foes come on whom nobody saw standing anywhere, in cells.
/// PLACEHOLDERS.
const PREY_OFF: i64 = 9;
const BEASTS_OFF: i64 = 14;
const PEOPLE_OFF: i64 = 5;
/// How far apart a line of them stands, in cells.
const ABREAST: i64 = 2;

/// Who stands where on the ground as a fight begins there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stands {
    pub player: Spot,
    /// Where the player looks. Foes nobody saw come from there.
    pub facing: Way,
    /// Everyone else whose place on the ground is known.
    pub people: BTreeMap<PersonId, Spot>,
}

impl World {
    /// Whether the fight that is on can be fought in real time on the ground:
    /// any but one that has begun by rounds.
    pub fn may_fight_here(&self) -> bool {
        self.fight.as_ref().is_some_and(|active| {
            active.live.is_none() && active.fight.round == 1 && active.fight.outcome.is_none()
        })
    }

    /// Whether a fight in real time is on, its fallen still to be dealt with
    /// or not.
    pub fn fights_live(&self) -> bool {
        self.fight.as_ref().is_some_and(|a| a.live.is_some())
    }

    /// Whether a fight in real time is on and nobody has won it.
    pub fn fight_goes_on_live(&self) -> bool {
        self.fights_live()
            && self
                .fight
                .as_ref()
                .is_some_and(|active| active.fight.outcome.is_none())
    }

    /// Puts the fight that has just begun on the ground where the party
    /// stands, to be fought in real time ([`super::super::live`]). Everyone
    /// starts where they stand; foes with no place of their own come from
    /// where the player looks. Whether it could be
    /// ([`World::may_fight_here`]); if not, it goes by rounds.
    pub fn fight_here(&mut self, ground: &dyn Footing, stands: &Stands) -> bool {
        let here = stands.player.cell();
        if !self.may_fight_here() || ground.at(here).is_none() {
            return false;
        }
        let Some(active) = self.fight.as_ref() else {
            return false;
        };
        let player = self.player_id();
        let reach = Reach::around(ground, here, None);
        let mut at: BTreeMap<ActorKey, (Spot, Way)> = BTreeMap::new();
        // The player first, who stands where they stand; then the party; then
        // the foes, each side by key.
        let mut order: Vec<&Combatant> = active.fight.fighters.values().collect();
        order.sort_by_key(|f| {
            let is_player = active.person_of(f.key) == player;
            (f.side != Side::PARTY, !is_player, f.key)
        });
        let mut line: BTreeMap<Side, i64> = BTreeMap::new();
        let mut beasts = active.mobs_stood.iter();
        for fighter in order {
            let person = active.person_of(fighter.key);
            let ours = fighter.side == Side::PARTY;
            let known = match person {
                Some(id) if Some(id) == player => Some(stands.player),
                Some(id) => stands.people.get(&id).copied(),
                None => beasts.next().map(|&cell| Spot::middle(cell)),
            };
            let limit = if ours { NEAR_PLAYER } else { ON_THE_GROUND } * CELL;
            let known = known.filter(|spot| spot.distance(stands.player) <= limit);
            let spot = known.unwrap_or_else(|| {
                // In a line across where the player looks: 0, 1, -1, 2, -2.
                let nth = line.entry(fighter.side).or_default();
                *nth += 1;
                let aside = (*nth / 2) * if *nth % 2 == 0 { 1 } else { -1 };
                let ahead = match (ours, &active.cause) {
                    (true, _) => -ABREAST,
                    (false, FightCause::Hunt { .. }) => PREY_OFF,
                    (false, _) if person.is_none() => BEASTS_OFF,
                    (false, _) => PEOPLE_OFF,
                };
                let wanted = stands
                    .player
                    .along(stands.facing, ahead * CELL)
                    .along(stands.facing.turned(2), aside * ABREAST * CELL);
                let free = reach
                    .cells
                    .iter()
                    .map(|&(cell, _)| Spot::middle(cell))
                    .filter(|spot| at.values().all(|(other, _)| other.distance(*spot) >= CELL))
                    .min_by_key(|spot| spot.distance(wanted));
                free.unwrap_or(stands.player)
            });
            let unaware = active.fight.ai.unaware.contains(&fighter.key);
            let facing = if ours {
                stands.facing
            } else {
                let to_player = Way::between(spot, stands.player).unwrap_or(stands.facing);
                to_player.turned(if unaware { 4 } else { 0 })
            };
            at.insert(fighter.key, (spot, facing));
        }
        let kinds = active
            .people
            .iter()
            .filter_map(|(&key, &id)| Some((key, self.arm_of(id)?)))
            .collect();
        let player = player.and_then(|id| {
            let mut people = active.people.iter();
            people
                .find(|(_, &person)| person == id)
                .map(|(key, _)| *key)
        });
        let mut live = Live::new(&active.fight, player, &at, &kinds);
        for (key, body) in &mut live.bodies {
            let style = active
                .person_of(*key)
                .and_then(|id| self.fight_styles.get(&id));
            body.orders.style = style.copied().unwrap_or_default();
        }
        let active = self.fight.as_mut().expect("checked above");
        active.fight.grid = FightGrid {
            origin: Some(here),
            ..FightGrid::open(1, 1)
        };
        live.place(&mut active.fight);
        active.party_stood = Some(here);
        active.live = Some(live);
        true
    }

    /// The kind of the weapon in `id`'s hands ([`crate::trade::Good::arm`]),
    /// if it is known.
    fn arm_of(&self, id: PersonId) -> Option<String> {
        let held = self.person(id)?.sheet.as_ref()?.held_weapon()?;
        trade_book().good_of(held)?.arm.clone()
    }

    /// `command` puts something in the hands of one of the party, or takes it
    /// out, in the middle of a fight in real time. If they are in the fight
    /// they go on with what they hold then ([`Live::rearm`]).
    pub(crate) fn change_hands(&mut self, command: Command) -> Result<Vec<Event>, CommandError> {
        let (slot, who) = match &command {
            Command::Equip { slot, who, .. } | Command::Unequip { slot, who } => (*slot, *who),
            _ => return Err(CommandError::InFight),
        };
        if !HANDS.contains(&slot) {
            return Err(CommandError::NotInAFight);
        }
        // What is left of a weapon goes with it.
        let active = self.fight.take().ok_or(CommandError::NoFight)?;
        self.wear_weapons(&active);
        self.fight = Some(active);
        let who = who.or(self.player_id());
        let sheet = |world: &World| {
            let person = world.person(who?)?;
            let key = ActorKey::person(&person.key);
            let sheet = person.sheet.as_ref()?;
            Some(Combatant::from_sheet(
                key,
                Side::PARTY,
                Cell::new(0, 0),
                sheet,
            ))
        };
        let before = sheet(self);
        let events = match command {
            Command::Equip { item, slot, who } => self.equip(item, slot, who)?,
            Command::Unequip { slot, who } => self.unequip(slot, who)?,
            _ => Vec::new(),
        };
        let (Some(before), Some(now)) = (before, sheet(self)) else {
            return Ok(events);
        };
        let arm = who.and_then(|id| self.arm_of(id));
        if let Some(active) = self.fight.as_mut() {
            if let Some(fighter) = active.fight.fighters.get_mut(&now.key) {
                fighter.change_hands(&before, &now);
                if let Some(live) = active.live.as_mut() {
                    live.rearm(&active.fight, now.key, arm.as_deref());
                }
            }
        }
        Ok(events)
    }

    /// What puts the next weapon of the party's in the hands of `who`, or of
    /// the player: of those in their hands and in everyone's packs, by name,
    /// the one after what they hold.
    pub fn next_weapon(&self, who: Option<PersonId>) -> Result<Vec<Command>, CommandError> {
        let id = who.or(self.player_id());
        let person = id.and_then(|id| self.person(id));
        let sheet = person.and_then(|person| person.sheet.as_ref());
        let sheet = sheet.ok_or(CommandError::NoPlayer)?;
        let now = sheet.held_weapon().map(|item| item.name.as_str());
        let packs = self.party().filter_map(|person| person.sheet.as_ref());
        let others: BTreeMap<&str, EquipSlot> = packs
            .flat_map(|sheet| &sheet.inventory)
            .filter(|item| item.weapon().is_some() && Some(item.name.as_str()) != now)
            .filter_map(|item| Some((item.name.as_str(), item.slot?)))
            .filter(|(_, slot)| HANDS.contains(slot))
            .collect();
        let after = others.iter().find(|(name, _)| Some(**name) > now);
        let next = after.or(others.iter().next());
        let (item, slot) = next.ok_or(CommandError::NoOtherWeapon)?;
        Ok(self.take_in_hand(item, *slot, who))
    }

    /// What has `who`, or the player, fight with the weapon called `item`
    /// from the party's packs: whatever else is in that hand is put away, and
    /// a weapon in the other, which would be used instead.
    pub fn take_in_hand(&self, item: &str, slot: EquipSlot, who: Option<PersonId>) -> Vec<Command> {
        let person = who.or(self.player_id()).and_then(|id| self.person(id));
        let sheet = person.and_then(|person| person.sheet.as_ref());
        let in_the_way = |hand: &EquipSlot| {
            let held = sheet.and_then(|sheet| sheet.in_slot(*hand));
            held.is_some_and(|held| *hand == slot || held.weapon().is_some())
        };
        let mut commands: Vec<Command> = HANDS
            .into_iter()
            .filter(in_the_way)
            .map(|slot| Command::Unequip { slot, who })
            .collect();
        commands.push(Command::Equip {
            item: item.to_string(),
            slot,
            who,
        });
        commands
    }

    /// Plays the fight in real time on by one tick for each of `hands`, what
    /// the player does in it. Stops early when the fight is decided.
    pub fn fight_on(
        &mut self,
        ground: &dyn Footing,
        hands: &[Hand],
    ) -> Result<Vec<Event>, CommandError> {
        let daylight = self.is_daylight();
        let active = self.fight.as_mut().ok_or(CommandError::NoFight)?;
        let live = active.live.as_mut().ok_or(CommandError::NoFight)?;
        let was = std::mem::replace(&mut active.fight.ai.daylight, daylight);
        if daylight && !was {
            live.lose_heart(&mut active.fight);
        }
        let mut combat = Vec::new();
        for hand in hands {
            if active.fight.outcome.is_some() {
                break;
            }
            combat.extend(live.tick(&mut active.fight, ground, Some(hand)));
            if live.tick.is_multiple_of(u64::from(TICKS_PER_SECOND)) {
                active.seconds += 1;
            }
        }
        if combat.is_empty() && active.seconds < 60 {
            return Ok(Vec::new());
        }
        let round = active.fight.round;
        Ok(self.write_blows(round, combat, BTreeMap::new()))
    }

    /// The player tells one of their people what to do in the fight in real
    /// time that is on. How they are to fight is kept for the fights after it.
    pub fn tell(&mut self, who: ActorKey, what: Tell) -> Result<(), CommandError> {
        let active = self.fight.as_mut().ok_or(CommandError::NoFight)?;
        let live = active.live.as_mut().ok_or(CommandError::NoFight)?;
        if !live.tell(&active.fight, who, what) {
            return Err(CommandError::NotYourFighter(who));
        }
        if let (Tell::Fight(style), Some(id)) = (what, active.person_of(who)) {
            self.fight_styles.insert(id, style);
        }
        Ok(())
    }

    /// Whether the player may call off the chase now ([`Live::may_let_go`]).
    pub fn may_let_them_go(&self) -> bool {
        self.fight.as_ref().is_some_and(|active| {
            let live = active.live.as_ref();
            live.is_some_and(|live| live.may_let_go(&active.fight))
        })
    }

    /// The player calls off the chase of those who run, which ends the fight.
    pub fn let_them_go(&mut self) -> Result<Vec<Event>, CommandError> {
        let active = self.fight.as_mut().ok_or(CommandError::NoFight)?;
        let live = active.live.as_mut().ok_or(CommandError::NoFight)?;
        let gone = live
            .let_go(&mut active.fight)
            .ok_or(CommandError::StillNear(rules().let_go_at))?;
        let round = active.fight.round;
        Ok(self.write_blows(round, gone, BTreeMap::new()))
    }
}
