//! Taking captives (Death and Capture design, step S7; approved, Casimir,
//! 22 Dec 2026).
//!
//! The player can take a fallen foe captive ([`crate::combat::Fate::Capture`]).
//! They walk bound with the party, each watched by one companion who watches
//! nobody else, so a party of the player alone takes nobody. Only adults are
//! taken. A captive is with the party wherever it goes but is not of it: they
//! never fight, trade or answer when spoken to, and stand nowhere else.
//!
//! What can be done with one: hand them to a guard or a magistrate, take a
//! ransom from their own people, let them go, or take them in once they think
//! well enough of the player. They think a little better for each night they
//! are kept. Killing one is murder, whoever they are: the ruling of 8 December
//! that harming a bandit is no crime is for fights.
//!
//! A captive gets away when the companion watching them is lost, when the
//! party is beaten or held itself, and, on a night nobody keeps watch, one
//! time in five.
//!
//! Who is captive is on the person ([`crate::Person::captive`]) and nowhere
//! else, so nobody can be captive in two places.

use serde::{Deserialize, Serialize};

use crate::captivity::{CaptiveOption, CaptivePage};
use crate::character::{MAX_ATTITUDE, MIN_ATTITUDE};
use crate::faction::MIN_HOSTILITY;
use crate::favor::KILL_THE_YIELDED;
use crate::mythos::Tone;
use crate::rng::{derive, roll_chance, DOMAIN_CAPTIVITY};
use crate::text::{coins_text, person_name};
use crate::{
    Command, CommandError, Event, FactionId, FactionKind, Item, ItemType, Person, PersonId, Role,
    World,
};

/// Nobody younger is taken captive.
pub const YOUNGEST_CAPTIVE: u32 = 18;
/// Out of 100, the odds that a captive slips away on a night nobody watches.
pub const SLIP_AWAY: u32 = 20;
/// What the court gives for a robber, in silver.
pub const ROBBER_SILVER: u32 = 1;
/// How much less hostile the county is for a robber handed over. PLACEHOLDER.
pub const ROBBER_GOODWILL: u32 = 2;
/// What a captive's people pay, in silver, and in gold for one of a Line.
pub const RANSOM_SILVER: u32 = 10;
pub const RANSOM_LINE_GOLD: u32 = 2;
/// How much more hostile those who paid are after it. PLACEHOLDER.
pub const RANSOM_REMEMBERED: u32 = 5;
/// How much better a captive thinks of the player for each night they are
/// kept. PLACEHOLDER.
pub const NIGHT_REGARD: u32 = 5;
/// How much better, for being let go. PLACEHOLDER.
pub const RELEASE_REGARD: u32 = 15;
/// The attitude at which a captive asks to join. PLACEHOLDER.
pub const JOINS_AT: u32 = 50;

/// A field under [`DOMAIN_CAPTIVITY`], whose other draws are keyed by two
/// minutes and not three numbers.
const DRAW_SLIP: u64 = 7;

/// How someone is held by the party ([`Person::captive`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captive {
    /// The companion who watches them, and nobody else.
    pub guard: PersonId,
    /// The minute they were taken, as [`World::absolute_minute`] counts them.
    pub since: u64,
    /// True when their side opened the fight they were taken in.
    #[serde(default)]
    pub began_it: bool,
    /// The player has been warned today that killing them is a grave act.
    #[serde(default)]
    pub warned: bool,
}

/// What the player does with a captive on the way ([`Command::Captives`]).
/// Handing one over and taking a ransom are done in a talk
/// ([`crate::Action::GiveUpCaptive`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptiveDeal {
    Release,
    /// Take them into the party. Only once they ask to.
    Recruit,
    /// Murder, whoever they are.
    Kill,
}

/// How someone stopped being the party's captive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptiveEnd {
    /// Handed to the law. `copper` is what it gave for them: nothing for
    /// anyone but a robber, and it let the others go.
    HandedOver {
        to: PersonId,
        copper: u32,
    },
    Ransomed {
        by: PersonId,
        copper: u32,
    },
    Released,
    /// Gone in the night.
    SlippedAway,
    /// Whoever watched them is gone, or the party was beaten or held.
    Unwatched,
}

fn is_robber(person: &Person) -> bool {
    let sheet = person.sheet.as_ref();
    sheet.is_some_and(|sheet| sheet.primary == FactionId::BANDIT)
}

impl World {
    /// The party's captives, in the order of the people table.
    pub fn captives(&self) -> Vec<PersonId> {
        let people = self.people.iter().enumerate();
        people
            .filter(|(_, person)| person.captive.is_some())
            .map(|(i, _)| PersonId(i as u32))
            .collect()
    }

    /// A living companion who watches nobody yet.
    fn free_companion(&self) -> Option<PersonId> {
        let player = self.player_id();
        let watching = |id| {
            let mut held = self.people.iter().filter_map(|person| person.captive);
            held.any(|captive| captive.guard == id)
        };
        let mut party = self.party_members().into_iter();
        party.find(|id| Some(*id) != player && !watching(*id))
    }

    /// Who would watch `id` if they were taken captive now, or why they
    /// cannot be.
    pub fn can_take_captive(&self, id: PersonId) -> Result<PersonId, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.dead {
            return Err(CommandError::Dead(id));
        }
        if person.sold.is_some() {
            return Err(CommandError::OutOfReach);
        }
        if person.in_party || person.captive.is_some() {
            return Err(CommandError::AlreadyInParty);
        }
        let sheet = person.sheet.as_ref().ok_or(CommandError::NotAnNpc)?;
        if sheet.age < YOUNGEST_CAPTIVE {
            return Err(CommandError::TooYoungToHold);
        }
        self.free_companion().ok_or(CommandError::NobodyToGuard)
    }

    /// Binds `id`, watched by `guard`.
    pub(crate) fn bind(&mut self, id: PersonId, guard: PersonId, began_it: bool) {
        self.npc_walks.remove(&id);
        let since = self.absolute_minute();
        let person = &mut self.people[id.index()];
        person.stay = None;
        person.homeward = None;
        person.captive = Some(Captive {
            guard,
            since,
            began_it,
            warned: false,
        });
    }

    fn held_captive(&self, id: PersonId) -> Result<Captive, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        person.captive.ok_or(CommandError::NotACaptive)
    }

    /// See [`Command::Captives`].
    pub(crate) fn deal_with_captive(
        &mut self,
        id: PersonId,
        deal: CaptiveDeal,
    ) -> Result<Vec<Event>, CommandError> {
        let captive = self.held_captive(id)?;
        match deal {
            CaptiveDeal::Release => {
                let regard = self.regard(id, i64::from(RELEASE_REGARD));
                let mut events = vec![self.untie(id, CaptiveEnd::Released)];
                events.extend(regard);
                let at = self.party_at;
                let text = format!("let a captive go near {}", self.place_name(at));
                let key = format!("let-go-{}", at.index());
                events.extend(self.start_tale(&key, &text, at, Tone::Honoured, 1));
                Ok(events)
            }
            CaptiveDeal::Recruit => {
                if !self.asks_to_join(id) {
                    return Err(CommandError::NotRecruitable);
                }
                self.join(id, true)
            }
            CaptiveDeal::Kill => {
                if self.is_essential(id) {
                    return Err(CommandError::Essential(id));
                }
                // A captive has yielded, so killing one is a grave act: the
                // first time only warns.
                if !captive.warned {
                    let warned = Captive {
                        warned: true,
                        ..captive
                    };
                    self.people[id.index()].captive = Some(warned);
                    return Ok(vec![Event::GraveActWarned {
                        act: KILL_THE_YIELDED.to_string(),
                    }]);
                }
                let by = self.player_id();
                let mut events = self.die(id, by, true);
                events.extend(self.offend(KILL_THE_YIELDED)?);
                Ok(events)
            }
        }
    }

    /// Whether the captive `id` would join the party.
    pub fn asks_to_join(&self, id: PersonId) -> bool {
        self.held_captive(id).is_ok()
            && self
                .standing(id)
                .is_some_and(|standing| standing.attitude >= JOINS_AT)
    }

    /// They are no longer captive, and go home; a robber goes back to the
    /// roads.
    fn untie(&mut self, id: PersonId, how: CaptiveEnd) -> Event {
        self.people[id.index()].captive = None;
        if !self.people[id.index()].out_of_sight {
            self.sent_home(id);
        }
        Event::CaptiveGone { person: id, how }
    }

    pub(crate) fn regard(&mut self, id: PersonId, by: i64) -> Option<Event> {
        let sheet = self.people[id.index()].sheet.as_mut()?;
        let Role::Npc { attitude, .. } = &mut sheet.role else {
            return None;
        };
        let (least, most) = (i64::from(MIN_ATTITUDE), i64::from(MAX_ATTITUDE));
        let index = (i64::from(*attitude) + by).clamp(least, most) as u32;
        let changed = index != *attitude;
        *attitude = index;
        changed.then_some(Event::AttitudeChanged { person: id, index })
    }

    /// The faction of the captive `id` that `speaker` would pay a ransom for,
    /// and how much in copper: a Line's before any other. Robbers are nobody's
    /// to buy back.
    fn ransom_from(&self, speaker: PersonId, id: PersonId) -> Option<(FactionId, u32)> {
        let person = self.person(id)?;
        let sheet = person.sheet.as_ref().filter(|_| !is_robber(person))?;
        let theirs = self.person(speaker)?;
        let theirs = theirs.sheet.as_ref().filter(|_| !theirs.in_party)?;
        let shared: Vec<&FactionId> = std::iter::once(&sheet.primary)
            .chain(&sheet.secondary)
            .filter(|f| **f != FactionId::PLAYER && **f != FactionId::BANDIT)
            .filter(|f| self.is_active(f) && theirs.belongs_to(f))
            .collect();
        let is_line =
            |f: &&&FactionId| self.faction(f).is_some_and(|f| f.kind == FactionKind::Line);
        let worth = |coin: ItemType, n: u32| coin.coin_value().unwrap_or_default() * n;
        match shared.iter().find(is_line) {
            Some(line) => Some(((*line).clone(), worth(ItemType::Gold, RANSOM_LINE_GOLD))),
            None => Some((
                (*shared.first()?).clone(),
                worth(ItemType::Silver, RANSOM_SILVER),
            )),
        }
    }

    /// What `speaker` would take captives for: each captive, and the ransom
    /// or `None` for handing them to the law.
    pub(crate) fn takes_captives(&self, speaker: PersonId) -> Vec<(PersonId, Option<u32>)> {
        let mut out = Vec::new();
        for id in self.captives() {
            if let Some((_, copper)) = self.ransom_from(speaker, id) {
                out.push((id, Some(copper)));
            }
            if self.county_served_by(speaker).is_some() {
                out.push((id, None));
            }
        }
        out
    }

    /// See [`crate::Action::GiveUpCaptive`].
    pub(crate) fn give_up_captive(
        &mut self,
        speaker: PersonId,
        key: &str,
        ransom: bool,
    ) -> Result<Vec<Event>, CommandError> {
        let id = self.person_by_key(key).ok_or(CommandError::NotACaptive)?;
        let captive = self.held_captive(id)?;
        if ransom {
            let paid = self.ransom_from(speaker, id);
            let (faction, copper) = paid.ok_or(CommandError::NoRansom)?;
            let how = CaptiveEnd::Ransomed {
                by: speaker,
                copper,
            };
            let mut events = vec![self.untie(id, how)];
            self.pay_the_player(copper);
            events.extend(self.shift_hostility(faction, i64::from(RANSOM_REMEMBERED))?);
            return Ok(events);
        }
        let county = self
            .county_served_by(speaker)
            .ok_or(CommandError::NobodyToTalkTo)?;
        let robber = is_robber(&self.people[id.index()]);
        let silver = if robber { ROBBER_SILVER } else { 0 };
        let copper = silver * ItemType::Silver.coin_value().unwrap_or_default();
        let how = CaptiveEnd::HandedOver {
            to: speaker,
            copper,
        };
        let mut events = vec![self.untie(id, how)];
        if robber {
            // ASSUMPTION: the court keeps them, so their road is without
            // them.
            for band in &mut self.bands {
                band.people.retain(|other| *other != id);
            }
            self.pay_the_player(copper);
            events.extend(self.shift_hostility(county, -i64::from(ROBBER_GOODWILL))?);
        } else if !captive.began_it {
            let by = self.player_id();
            events.extend(self.combat_crime("assault", id, by));
        }
        Ok(events)
    }

    pub(crate) fn pay_the_player(&mut self, copper: u32) {
        let player = self.player_id().map(PersonId::index);
        let sheet = player.and_then(|i| self.people[i].sheet.as_mut());
        let Some(sheet) = sheet else {
            return;
        };
        let mut left = copper;
        for coin in [ItemType::Gold, ItemType::Silver, ItemType::Copper] {
            let value = coin.coin_value().unwrap_or(1);
            if left >= value {
                sheet.carry(Item::supply(coin, left / value));
                left %= value;
            }
        }
    }

    pub(crate) fn shift_hostility(
        &mut self,
        from: FactionId,
        by: i64,
    ) -> Result<Vec<Event>, CommandError> {
        let now = self.base_hostility_toward(&from, &FactionId::PLAYER);
        let (least, most) = (
            i64::from(MIN_HOSTILITY),
            i64::from(crate::faction::MAX_HOSTILITY),
        );
        let index = (i64::from(now) + by).clamp(least, most) as u32;
        if index == now {
            return Ok(Vec::new());
        }
        self.set_hostility(from, FactionId::PLAYER, index)
    }

    /// The party has slept a night, `watched` by one of them or not. Asked
    /// once the night is over.
    pub(crate) fn captives_night(&mut self, watched: bool, events: &mut Vec<Event>) {
        for id in self.captives() {
            let key = [self.absolute_minute(), u64::from(id.0), DRAW_SLIP];
            let draw = derive(self.game_seed(), DOMAIN_CAPTIVITY, &key);
            if let Some(captive) = &mut self.people[id.index()].captive {
                captive.warned = false;
            }
            if !watched && roll_chance(draw, SLIP_AWAY) {
                events.push(self.untie(id, CaptiveEnd::SlippedAway));
            } else {
                events.extend(self.regard(id, i64::from(NIGHT_REGARD)));
            }
        }
    }

    /// Everyone the party can no longer hold gets away: a captive whose own
    /// guard is lost, and all of them once the party is held. Asked after
    /// every command.
    pub(crate) fn settle_captives(&mut self, events: &mut Vec<Event>) {
        let party = self.party_members();
        for id in self.captives() {
            let guard = self.people[id.index()].captive.map(|captive| captive.guard);
            if self.is_held() || !guard.is_some_and(|guard| party.contains(&guard)) {
                events.push(self.untie(id, CaptiveEnd::Unwatched));
            }
        }
    }

    /// The party was beaten, and its captives get away.
    pub(crate) fn lose_captives(&mut self, events: &mut Vec<Event>) {
        for id in self.captives() {
            events.push(self.untie(id, CaptiveEnd::Unwatched));
        }
    }

    /// What the screen shows of the party's captives. `None` when it has
    /// none. PLACEHOLDER words.
    pub fn captives_page(&self) -> Option<CaptivePage> {
        let mut lines = Vec::new();
        let mut choices = Vec::new();
        for id in self.captives() {
            let Ok(captive) = self.held_captive(id) else {
                continue;
            };
            let (name, guard) = (person_name(self, id), person_name(self, captive.guard));
            let mut option = |label: String, deal| {
                choices.push(CaptiveOption {
                    label,
                    command: Command::Captives { person: id, deal },
                    why_not: None,
                })
            };
            lines.push(format!("{name} walks bound, watched by {guard}."));
            if self.asks_to_join(id) {
                lines.push(format!("{name} asks to come with you, unbound."));
                option(format!("Take {name} in"), CaptiveDeal::Recruit);
            }
            option(format!("Let {name} go"), CaptiveDeal::Release);
            if !self.is_essential(id) {
                let anyway = if captive.warned { " anyway" } else { "" };
                option(format!("Kill {name}{anyway} (murder)"), CaptiveDeal::Kill);
            }
            if captive.warned {
                lines.extend(self.conscience(KILL_THE_YIELDED));
            }
        }
        if lines.is_empty() {
            return None;
        }
        lines.push(
            "A guard or a magistrate will take a captive, and their own people may pay for one."
                .to_string(),
        );
        Some(CaptivePage {
            title: "Your captives".to_string(),
            lines,
            choices,
        })
    }
}

/// How a captive's going is told. PLACEHOLDER words.
pub(crate) fn gone_line(world: &World, person: PersonId, how: CaptiveEnd) -> String {
    let name = person_name(world, person);
    match how {
        CaptiveEnd::HandedOver { to, copper: 0 } => {
            format!(
                "{} hears {name} out, and lets them go.",
                person_name(world, to)
            )
        }
        CaptiveEnd::HandedOver { to, copper } => format!(
            "{} takes {name}, and gives you {}.",
            person_name(world, to),
            coins_text(copper)
        ),
        CaptiveEnd::Ransomed { by, copper } => format!(
            "{} pays {} for {name}, and will remember it.",
            person_name(world, by),
            coins_text(copper)
        ),
        CaptiveEnd::Released => format!("You let {name} go."),
        CaptiveEnd::SlippedAway => format!("{name} slipped away in the night."),
        CaptiveEnd::Unwatched => format!("With nobody to watch them, {name} gets away."),
    }
}
