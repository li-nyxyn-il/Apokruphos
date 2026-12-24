//! Being held (Death and Capture design, step S3; approved, Casimir, 22 Dec
//! 2026).
//!
//! A lost fight can leave the Pylgrym captive ([`crate::combat::Fate::Capture`]),
//! together with every companion who went down beside them. Whoever fled is
//! free. The world keeps moving while they are held, and each day the player
//! chooses one thing ([`CaptiveChoice`]): send for ransom, try to escape,
//! talk, or wait.
//!
//! **There is always a way out.** A companion who got away comes on the
//! third night, and everyone is let go on the tenth day whatever happens.
//! Both go by the clock and not by the choices, so no jump of the clock can
//! skip them ([`World::captivity_tick`]).
//!
//! Robbers keep the coins and the trade goods. Everything else they took is
//! put by, and comes back however the party gets away. Story items are never
//! taken.
//!
//! Every number and every word here is a PLACEHOLDER.

use crate::calendar::{Date, MINUTES_PER_DAY, MINUTES_PER_HOUR};
use crate::character::EffectPayload;
use crate::character::MAX_ATTITUDE;
use crate::combat::{Severity, Wound};
use crate::command::AdvanceKind;
use crate::law::Sentence;
use crate::npc::Band;
use crate::rng::{derive, roll_chance, DOMAIN_CAPTIVITY};
use crate::text::{coins_text, list_text, person_name};
use crate::trade::trade_book;
use crate::units::{Terrain, TravelMode};
use crate::{
    CellPos, Command, CommandError, EquipSlot, Event, FactionId, GameMinutes, Item, PersonId,
    PlaceId, Role, RoleId, SiteId, SiteKind, World,
};
use serde::{Deserialize, Serialize};

/// Everyone is let go on this day. PLACEHOLDER.
pub const LONGEST_HELD_DAYS: u64 = 10;
/// The night a companion who got away comes for the others. PLACEHOLDER.
pub const RESCUE_NIGHT: u64 = 3;
/// The odds of an escape, out of 100: the start, then more for each
/// companion held too, and more when someone is free outside. PLACEHOLDER.
pub const ESCAPE_BASE: u32 = 30;
pub const ESCAPE_EACH_COMPANION: u32 = 15;
pub const ESCAPE_FRIEND_OUTSIDE: u32 = 20;
/// The best odds an escape can have. PLACEHOLDER.
pub const ESCAPE_BEST: u32 = 95;
/// A ransom, in copper: one gold, and one more for each level. PLACEHOLDER.
pub const RANSOM_STEP: u32 = 200;
/// How much a captor's attitude rises for a day's talk. PLACEHOLDER.
pub const TALK_REGARD: u32 = 5;
/// The attitude at which a captor who has been talked to lets the party go.
/// PLACEHOLDER.
pub const CAPTOR_LIKES_AT: u32 = 60;
/// A new day's choice opens at this hour. PLACEHOLDER.
pub const DAWN_HOUR: u32 = 6;
/// An escape waits for this hour. PLACEHOLDER.
pub const NIGHTFALL_HOUR: u32 = 22;
/// The least time a messenger takes there and back. PLACEHOLDER.
const SHORTEST_ERRAND: u64 = 120;
/// How far a wronged family takes a captive home, by horse. Further than
/// this they hold them where they are. PLACEHOLDER.
const SEAT_WITHIN: GameMinutes = GameMinutes::from_hours(48);

/// What sort of people hold the party, which decides where and what they
/// want.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CaptorKind {
    /// They hold the party where it fell, and keep coins and trade goods.
    Robbers,
    /// The city court, or the palace or a gate where there is none.
    Law,
    /// Someone with a quarrel: at their own seat, when it is near.
    Family,
}

impl CaptorKind {
    pub const ALL: [CaptorKind; 3] = [CaptorKind::Robbers, CaptorKind::Law, CaptorKind::Family];

    pub fn name(self) -> &'static str {
        match self {
            CaptorKind::Robbers => "Robbers",
            CaptorKind::Law => "The law",
            CaptorKind::Family => "A wronged family",
        }
    }
}

/// Who pays a ransom, and is owed it after.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Lender {
    Person(PersonId),
    Faction(FactionId),
}

/// What the Pylgrym owes for a ransom somebody paid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Debt {
    pub to: Lender,
    pub copper: u32,
    pub since: Date,
}

/// A message sent for ransom, and when the coins come.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ransom {
    pub from: Lender,
    pub copper: u32,
    /// The minutes it left and comes back at, as
    /// [`World::absolute_minute`] counts them.
    pub sent: u64,
    pub due: u64,
}

/// Something taken off a captive, to be given back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    pub person: PersonId,
    pub item: Item,
    /// The slot it was worn in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<EquipSlot>,
}

/// The party held captive. Where they are is where the party is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captivity {
    pub kind: CaptorKind,
    /// Who answers for it, and who can be talked to.
    #[serde(default)]
    pub by: Option<PersonId>,
    /// The minute it began, as [`World::absolute_minute`] counts them.
    pub since: u64,
    /// The companions held too.
    #[serde(default)]
    pub with: Vec<PersonId>,
    /// The companions who got away.
    #[serde(default)]
    pub away: Vec<PersonId>,
    /// What will be given back.
    #[serde(default)]
    pub taken: Vec<Taken>,
    #[serde(default)]
    pub ransom: Option<Ransom>,
    /// The day's choice is made until this minute.
    #[serde(default)]
    pub chosen_until: u64,
    /// True once the captor has been talked to.
    #[serde(default)]
    pub talked: bool,
    /// What the law holds the player for. Its days stand in for the tenth
    /// day, and a companion outside waits rather than make it worse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sentence: Option<Sentence>,
}

/// The one thing a captive does with the day ([`crate::Command::Captive`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptiveChoice {
    /// Send to a friend or a faction for the ransom
    /// ([`World::ransom_offers`]).
    Ransom { from: Lender },
    /// Try to get away tonight ([`World::escape_odds`]).
    Escape,
    /// Talk to whoever answers for it. They think a little better of the
    /// player for it, and once they like them they let the party go.
    Talk,
    /// Pay the law its blood price, with what it took off the player too.
    /// Open at any hour.
    Pay,
    /// Let the time pass until the next dawn. Always open.
    Wait,
}

/// How a captivity ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Freedom {
    Ransomed {
        by: Lender,
        copper: u32,
    },
    Escaped,
    Rescued {
        by: PersonId,
    },
    /// The captor came to like the player.
    WonOver,
    /// The tenth day.
    LetGo,
    /// The days of a sentence are done.
    Served,
    /// The player paid the law.
    Paid {
        copper: u32,
    },
}

/// Someone who would pay the ransom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RansomOffer {
    pub from: Lender,
    pub copper: u32,
    /// There and back.
    pub time: GameMinutes,
}

/// What the screen shows while the party is held, or stopped by guards
/// ([`World::pressing_page`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptivePage {
    pub title: String,
    pub lines: Vec<String>,
    pub choices: Vec<CaptiveOption>,
}

/// One choice on the page. One with a `why_not` is shown but cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptiveOption {
    pub label: String,
    /// What it does.
    pub command: Command,
    pub why_not: Option<String>,
}

const DAY: u64 = MINUTES_PER_DAY as u64;

/// The first dawn after minute `now`.
fn next_dawn(now: u64) -> u64 {
    let dawn = u64::from(DAWN_HOUR * MINUTES_PER_HOUR);
    let today = now / DAY * DAY + dawn;
    if today > now {
        today
    } else {
        today + DAY
    }
}

fn is_weapon(item: &Item) -> bool {
    matches!(item.slot, Some(EquipSlot::MainHand | EquipSlot::OffHand))
        || item
            .effects
            .iter()
            .any(|effect| matches!(effect.payload, EffectPayload::Weapon(_)))
}

/// Goods a merchant deals in. ASSUMPTION: food, water and wood stay with the
/// party, and so does anything no merchant takes.
fn is_trade_good(item: &Item) -> bool {
    !item.item_type.is_supply() && !is_weapon(item) && trade_book().good_of(item).is_some()
}

/// Whether captors take this at all. Never a story item.
fn is_taken(item: &Item) -> bool {
    !item.story && (crate::trade::is_coin(item) || is_weapon(item) || is_trade_good(item))
}

impl World {
    /// True while the party is held.
    pub fn is_held(&self) -> bool {
        self.captivity.is_some()
    }

    /// What sort of captor `by` is.
    pub(crate) fn captor_kind(&self, by: Option<PersonId>) -> CaptorKind {
        let person = by.and_then(|by| Some((by, self.person(by)?.sheet.as_ref()?)));
        let Some((by, sheet)) = person else {
            return CaptorKind::Robbers;
        };
        let guard = RoleId::new("guard");
        if sheet.primary == FactionId::BANDIT {
            CaptorKind::Robbers
        } else if std::iter::once(&sheet.primary)
            .chain(&sheet.secondary)
            .any(|faction| self.has_role(by, faction, &guard))
        {
            CaptorKind::Law
        } else {
            CaptorKind::Family
        }
    }

    /// Takes the Pylgrym captive, with the companions in `with`. Every other
    /// living companion got away.
    pub(crate) fn hold(
        &mut self,
        kind: CaptorKind,
        by: Option<PersonId>,
        with: Vec<PersonId>,
        sentence: Option<Sentence>,
    ) -> Vec<Event> {
        let Some(player) = self.player_id().filter(|_| !self.is_held()) else {
            return Vec::new();
        };
        let away: Vec<PersonId> = self
            .party_members()
            .into_iter()
            .filter(|id| *id != player && !with.contains(id))
            .collect();
        let mut taken = Vec::new();
        for id in std::iter::once(player).chain(with.iter().copied()) {
            taken.extend(self.take_off(id, kind, by));
        }
        self.conversation = None;
        self.conversation_node = None;
        self.conversation_hub = None;
        self.town_walk = None;
        let mut events: Vec<Event> = Vec::new();
        events.extend(self.end_ride(crate::caravan::RideOver::Left));
        // ASSUMPTION: their own animals, and the wagon they drive, come too.
        events.extend(self.settle_animals());
        let now = self.absolute_minute();
        self.captivity = Some(Captivity {
            kind,
            by,
            since: now,
            with: with.clone(),
            away: away.clone(),
            taken,
            ransom: None,
            chosen_until: 0,
            talked: false,
            sentence,
        });
        let road = match self.where_they_hold(kind, by) {
            Some((place, site, road)) => {
                self.taken_to(place, site);
                road
            }
            None => 0,
        };
        events.push(Event::Held {
            by,
            kind,
            with,
            away,
        });
        let line = format!("{} {}.", self.who_has("us"), self.where_we_are());
        events.extend(self.journal_line(line));
        // The way to a seat is part of being held.
        self.pass_until(now + road, &mut events);
        events
    }

    /// Takes what the captors want off `id`. What will be given back is
    /// returned; what robbers keep goes to `by`.
    fn take_off(&mut self, id: PersonId, kind: CaptorKind, by: Option<PersonId>) -> Vec<Taken> {
        let Some(sheet) = self
            .people
            .get_mut(id.index())
            .and_then(|person| person.sheet.as_mut())
        else {
            return Vec::new();
        };
        let (packed, left): (Vec<Item>, Vec<Item>) = std::mem::take(&mut sheet.inventory)
            .into_iter()
            .partition(is_taken);
        sheet.inventory = left;
        let (worn, left): (Vec<_>, Vec<_>) = std::mem::take(&mut sheet.equipped)
            .into_iter()
            .partition(|worn| !worn.item.story && is_weapon(&worn.item));
        sheet.equipped = left;
        let (kept, back): (Vec<Item>, Vec<Item>) = packed
            .into_iter()
            .partition(|item| kind == CaptorKind::Robbers && !is_weapon(item));
        if let Some(robber) = by
            .and_then(|by| self.people.get_mut(by.index()))
            .and_then(|person| person.sheet.as_mut())
        {
            for item in kept {
                robber.carry(item);
            }
        }
        let pack = back.into_iter().map(|item| (item, None));
        let hands = worn.into_iter().map(|worn| (worn.item, Some(worn.slot)));
        hands
            .chain(pack)
            .map(|(item, slot)| Taken {
                person: id,
                item,
                slot,
            })
            .collect()
    }

    /// Where these captors take the party, and the minutes on the way there.
    /// `None` when they hold it where it is.
    fn where_they_hold(
        &self,
        kind: CaptorKind,
        by: Option<PersonId>,
    ) -> Option<(PlaceId, Option<SiteId>, u64)> {
        match kind {
            CaptorKind::Robbers => None,
            CaptorKind::Law => {
                if self.journey.is_some() || self.off_road.is_some() {
                    return None;
                }
                let sites = &self.place(self.party_at)?.sites;
                let site = [SiteKind::Court, SiteKind::Palace, SiteKind::Gate]
                    .into_iter()
                    .find_map(|kind| sites.iter().position(|site| site.kind == kind))?;
                Some((self.party_at, Some(SiteId(site as u32)), 0))
            }
            CaptorKind::Family => {
                let seat = self.seat_of(by?)?;
                let road = self.rider_time(seat.0)?;
                (road <= SEAT_WITHIN).then(|| (seat.0, seat.1, u64::from(road.minutes())))
            }
        }
    }

    /// Where the people of `id` live: the head of their faction's own post,
    /// or theirs when it has no living head.
    fn seat_of(&self, id: PersonId) -> Option<(PlaceId, Option<SiteId>)> {
        let own = self.person(id)?;
        let head = own
            .sheet
            .as_ref()
            .and_then(|sheet| self.head_of(&sheet.primary))
            .and_then(|head| self.person(head))
            .filter(|head| !head.dead && head.sold.is_none() && !head.in_party);
        let home = head.unwrap_or(own);
        Some((home.at, home.site))
    }

    /// How long a rider takes from here to `to`. `None` when no road goes.
    fn rider_time(&self, to: PlaceId) -> Option<GameMinutes> {
        let journey = self.journey.or(self.off_road.map(|off| off.left));
        let (from, begun) = match journey {
            Some(journey) => (journey.from, journey.walked),
            None => (self.party_at, crate::Distance::default()),
        };
        let road = if from == to {
            crate::Distance::default()
        } else {
            self.shortest_route(from, to)?.length
        };
        Some(TravelMode::Horse.time_for(Terrain::Road, road + begun))
    }

    /// Stands the party in `place`, off any road.
    fn taken_to(&mut self, place: PlaceId, site: Option<SiteId>) {
        self.journey = None;
        self.off_road = None;
        self.strike_camp();
        self.party_at = place;
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            person.at = place;
        }
        let gate = self.place(place).and_then(|place| place.gate_for(None));
        self.party_site = site.or(gate);
        self.party_pos = None;
        self.party_pos = self.party_cell().map(CellPos::at_cell);
    }

    /// Lets the clock run to `minute`, or until the party is free.
    fn pass_until(&mut self, minute: u64, events: &mut Vec<Event>) {
        while self.is_held() {
            let left = minute.saturating_sub(self.absolute_minute());
            let step = left.min(u64::from(MINUTES_PER_HOUR)) as u32;
            let moved = self.advance(step, AdvanceKind::Spend);
            events.extend(moved.events);
            if moved.minutes == 0 {
                break;
            }
        }
    }

    /// Ends the captivity when its time has come. Every move of the clock
    /// ends here, and it asks only what the time is now, so no jump goes
    /// past a way out.
    pub(crate) fn captivity_tick(&mut self, events: &mut Vec<Event>) {
        let now = self.absolute_minute();
        let Some(held) = self.captivity.as_mut() else {
            return;
        };
        // A clock put back starts the days again, or the tenth would be
        // further off than ten days.
        if now < held.since {
            held.since = now;
            held.chosen_until = 0;
            if let Some(ransom) = &mut held.ransom {
                ransom.due = now + (ransom.due - ransom.sent);
                ransom.sent = now;
            }
        }
        let nights = now / DAY - held.since / DAY;
        let ransom = held.ransom.clone().filter(|ransom| ransom.due <= now);
        if let Some(ransom) = ransom {
            // Whoever would have paid may have died since.
            if self.can_still_pay(&ransom.from) {
                self.debts.push(Debt {
                    to: ransom.from.clone(),
                    copper: ransom.copper,
                    since: self.date,
                });
                let how = Freedom::Ransomed {
                    by: ransom.from,
                    copper: ransom.copper,
                };
                return self.go_free(how, events);
            }
            if let Some(held) = self.captivity.as_mut() {
                held.ransom = None;
            }
        }
        if let Some(sentence) = &self.captivity.as_ref().and_then(|h| h.sentence.clone()) {
            let since = self.captivity.as_ref().map_or(now, |held| held.since);
            if now >= since + u64::from(sentence.days) * DAY {
                self.go_free(Freedom::Served, events);
            }
            return;
        }
        if nights >= RESCUE_NIGHT {
            if let Some(by) = self.friend_outside() {
                self.come_from_camp(by);
                return self.go_free(Freedom::Rescued { by }, events);
            }
        }
        if nights >= LONGEST_HELD_DAYS {
            self.go_free(Freedom::LetGo, events);
        }
    }

    /// A living companion who got away, or was in the camp all along.
    fn friend_outside(&self) -> Option<PersonId> {
        let held = self.captivity.as_ref()?;
        let away = held.away.iter().copied();
        away.filter(|id| self.still_with_us(*id))
            .chain(self.camp_people())
            .next()
    }

    fn still_with_us(&self, id: PersonId) -> bool {
        self.person(id).is_some_and(|p| p.in_party && !p.dead)
    }

    fn can_still_pay(&self, lender: &Lender) -> bool {
        match lender {
            Lender::Person(id) => !self.is_lost(*id),
            Lender::Faction(faction) => self.is_active(faction),
        }
    }

    /// The captivity ends: everything put by goes back where it was.
    pub(crate) fn go_free(&mut self, how: Freedom, events: &mut Vec<Event>) {
        let Some(held) = self.captivity.take() else {
            return;
        };
        for Taken { person, item, slot } in held.taken {
            let Some(sheet) = self
                .people
                .get_mut(person.index())
                .and_then(|person| person.sheet.as_mut())
            else {
                continue;
            };
            match slot.filter(|slot| sheet.in_slot(*slot).is_none()) {
                Some(slot) => sheet.equipped.push(crate::Equipped { slot, item }),
                None => sheet.carry(item),
            }
        }
        if let Some(sentence) = &held.sentence {
            if let Freedom::Paid { copper } = how {
                let (_, spent) = self.party_pays(copper);
                events.push(Event::BloodPricePaid { copper });
                events.extend(spent);
            }
            if crate::law::settles(&how) {
                events.extend(self.close_crimes(&sentence.crimes));
            } else if how == Freedom::Escaped {
                events.extend(self.record_escape(sentence));
            }
        }
        let line = self.freed_line(&how);
        events.push(Event::Freed { how });
        events.extend(self.journal_line(line));
    }

    /// How the party got away, as the journal says it.
    pub(crate) fn freed_line(&self, how: &Freedom) -> String {
        match how {
            Freedom::Ransomed { by, copper } => format!(
                "{} paid {} for us, and we are free.",
                self.lender_name(by),
                coins_text(*copper)
            ),
            Freedom::Escaped => "We got away in the night.".to_string(),
            Freedom::Rescued { by } => {
                format!("{} came for us in the night.", person_name(self, *by))
            }
            Freedom::WonOver => "They let us go, and not unkindly.".to_string(),
            Freedom::Served => "We have served our days, and are free.".to_string(),
            Freedom::Paid { copper } => {
                format!("We paid {}, and are free.", coins_text(*copper))
            }
            Freedom::LetGo => "They have had enough of feeding us, and let us go.".to_string(),
        }
    }

    pub(crate) fn lender_name(&self, lender: &Lender) -> String {
        match lender {
            Lender::Person(id) => person_name(self, *id).to_string(),
            Lender::Faction(faction) => self.faction_name(faction),
        }
    }

    /// Out of 100, the odds that an escape tonight works.
    pub fn escape_odds(&self) -> Option<u32> {
        let held = self.captivity.as_ref()?;
        let with = held.with.iter().filter(|id| self.still_with_us(**id));
        let outside = match self.friend_outside() {
            Some(_) => ESCAPE_FRIEND_OUTSIDE,
            None => 0,
        };
        let odds = ESCAPE_BASE + ESCAPE_EACH_COMPANION * with.count() as u32 + outside;
        Some(odds.min(ESCAPE_BEST))
    }

    /// What the captors ask for the Pylgrym, in copper. The law asks its
    /// blood price.
    pub fn ransom_price(&self) -> u32 {
        let sentence = self.captivity.as_ref().and_then(|h| h.sentence.as_ref());
        if let Some(copper) = sentence.and_then(|sentence| sentence.copper) {
            return copper;
        }
        let sheet = self.player().and_then(|player| player.sheet.as_ref());
        let level = sheet.map_or(0, |sheet| sheet.level);
        RANSOM_STEP.saturating_mul(level.saturating_add(1))
    }

    /// Who would pay the ransom and could be back with it before the tenth
    /// day: anyone who holds the player in high regard, and any faction the
    /// player has joined, through its head. The quickest first.
    pub fn ransom_offers(&self) -> Vec<RansomOffer> {
        let Some(held) = self.captivity.as_ref() else {
            return Vec::new();
        };
        let now = self.absolute_minute();
        let ends = match &held.sentence {
            // Nobody can buy off what only a pardon ends.
            Some(sentence) if sentence.copper.is_none() => return Vec::new(),
            Some(sentence) => held.since + u64::from(sentence.days) * DAY,
            None => (held.since / DAY + LONGEST_HELD_DAYS) * DAY,
        };
        let copper = self.ransom_price();
        let captors = held
            .by
            .and_then(|by| self.person(by)?.sheet.as_ref())
            .map(|sheet| sheet.primary.clone());
        let offer = |from: Lender, whom: PersonId| {
            let person = self.person(whom).filter(|p| !p.dead && !p.in_party)?;
            let (at, _) = self.current_site_of(person)?;
            let errand = (u64::from(self.rider_time(at)?.minutes()) * 2).max(SHORTEST_ERRAND);
            (now + errand < ends).then(|| RansomOffer {
                from,
                copper,
                time: GameMinutes::new(errand as u32),
            })
        };
        let joined = self
            .player()
            .and_then(|player| player.sheet.as_ref())
            .map(|sheet| sheet.secondary.clone())
            .unwrap_or_default();
        let factions = joined
            .iter()
            .filter(|faction| Some(*faction) != captors.as_ref() && self.is_active(faction))
            .filter_map(|faction| offer(Lender::Faction(faction.clone()), self.head_of(faction)?));
        let friends = (0..self.people.len() as u32)
            .map(PersonId)
            .filter(|id| Some(*id) != held.by)
            .filter(|id| {
                let person = self.person(*id).and_then(|p| p.sheet.as_ref());
                person.is_some_and(|sheet| Some(&sheet.primary) != captors.as_ref())
            })
            .filter(|id| {
                self.standing(*id)
                    .is_some_and(|s| Band::of(s.attitude) == Band::High)
            })
            .filter_map(|id| offer(Lender::Person(id), id));
        let mut offers: Vec<RansomOffer> = friends.chain(factions).collect();
        offers.sort_by(|a, b| (a.time, &a.from).cmp(&(b.time, &b.from)));
        offers
    }

    /// See [`crate::Command::Captive`].
    pub(crate) fn captive(&mut self, choice: CaptiveChoice) -> Result<Vec<Event>, CommandError> {
        let held = self.captivity.as_ref().ok_or(CommandError::NotHeld)?;
        let now = self.absolute_minute();
        let any_hour = matches!(choice, CaptiveChoice::Wait | CaptiveChoice::Pay);
        if !any_hour && now < held.chosen_until {
            return Err(CommandError::ChosenToday);
        }
        let mut events = Vec::new();
        match choice {
            CaptiveChoice::Wait => self.pass_until(next_dawn(now), &mut events),
            CaptiveChoice::Pay => {
                let copper = self.blood_price().ok_or(CommandError::NeedsPardon)?;
                if self.purse_in_the_cell() < copper {
                    return Err(CommandError::CannotAfford);
                }
                self.go_free(Freedom::Paid { copper }, &mut events);
            }
            CaptiveChoice::Ransom { from } => {
                if held.ransom.is_some() {
                    return Err(CommandError::RansomSent);
                }
                let offer = self
                    .ransom_offers()
                    .into_iter()
                    .find(|offer| offer.from == from)
                    .ok_or(CommandError::NoRansom)?;
                self.day_is_spent();
                if let Some(held) = self.captivity.as_mut() {
                    held.ransom = Some(Ransom {
                        from: offer.from.clone(),
                        copper: offer.copper,
                        sent: now,
                        due: now + u64::from(offer.time.minutes()),
                    });
                }
                events.push(Event::RansomSent {
                    to: offer.from,
                    copper: offer.copper,
                    time: offer.time,
                });
            }
            CaptiveChoice::Escape => self.try_to_escape(&mut events),
            CaptiveChoice::Talk => {
                let by = self
                    .captor_to_talk_to()
                    .ok_or(CommandError::NobodyToTalkTo)?;
                self.day_is_spent();
                if let Some(held) = self.captivity.as_mut() {
                    held.talked = true;
                }
                events.extend(self.think_better(by));
                // A captor won over says so by opening the door.
                if self.captor_won_over().is_none() {
                    events.extend(self.converse(by).unwrap_or_default());
                }
            }
        }
        Ok(events)
    }

    /// What the law would take to let the player go now.
    fn blood_price(&self) -> Option<u32> {
        self.captivity.as_ref()?.sentence.as_ref()?.copper
    }

    /// The party's coins, with those that will be given back.
    fn purse_in_the_cell(&self) -> u32 {
        let taken = self.captivity.iter().flat_map(|held| &held.taken);
        let taken = taken.fold(0u32, |sum, taken| {
            let each = taken.item.item_type.coin_value().unwrap_or_default();
            sum.saturating_add(each.saturating_mul(taken.item.count))
        });
        self.party_purse().saturating_add(taken)
    }

    /// The day's choice is made: nothing more but waiting until dawn.
    fn day_is_spent(&mut self) {
        let dawn = next_dawn(self.absolute_minute());
        if let Some(held) = self.captivity.as_mut() {
            held.chosen_until = dawn;
        }
    }

    fn try_to_escape(&mut self, events: &mut Vec<Event>) {
        let now = self.absolute_minute();
        if (DAWN_HOUR..NIGHTFALL_HOUR).contains(&self.hour) {
            let dusk = now / DAY * DAY + u64::from(NIGHTFALL_HOUR * MINUTES_PER_HOUR);
            self.pass_until(dusk, events);
        }
        // The ransom may have come first.
        let (Some(odds), Some(held)) = (self.escape_odds(), self.captivity.as_ref()) else {
            return;
        };
        let now = self.absolute_minute();
        let dawn = next_dawn(now);
        let key = [held.since, dawn];
        if roll_chance(derive(self.game_seed(), DOMAIN_CAPTIVITY, &key), odds) {
            return self.go_free(Freedom::Escaped, events);
        }
        self.day_is_spent();
        if let Some(player) = self.player_id() {
            if let Some(sheet) = self.people[player.index()].sheet.as_mut() {
                let wound = Wound::new(Severity::Light, sheet.resilience);
                sheet.wounds.push(wound);
                sheet.health = sheet.health.min(sheet.max_health());
            }
            events.push(Event::EscapeFailed { person: player });
        }
        self.pass_until(dawn, events);
    }

    /// The captor, when they are alive and someone who can be talked to.
    fn captor_to_talk_to(&self) -> Option<PersonId> {
        let by = self.captivity.as_ref()?.by?;
        self.person(by).filter(|person| !person.dead)?;
        self.standing(by).map(|_| by)
    }

    fn think_better(&mut self, by: PersonId) -> Vec<Event> {
        let Some(sheet) = self.people[by.index()].sheet.as_mut() else {
            return Vec::new();
        };
        let Role::Npc { attitude, .. } = &mut sheet.role else {
            return Vec::new();
        };
        *attitude = attitude.saturating_add(TALK_REGARD).min(MAX_ATTITUDE);
        vec![Event::AttitudeChanged {
            person: by,
            index: *attitude,
        }]
    }

    /// The captor who has been talked to, likes the player and may let them
    /// go. The law may not.
    fn captor_won_over(&self) -> Option<PersonId> {
        let held = self.captivity.as_ref()?;
        if !held.talked || held.kind == CaptorKind::Law {
            return None;
        }
        let by = self.captor_to_talk_to()?;
        (self.standing(by)?.attitude >= CAPTOR_LIKES_AT).then_some(by)
    }

    /// A captor who has come to like the player lets them go once the talk
    /// is over. Asked after every command.
    pub(crate) fn captor_relents(&mut self, events: &mut Vec<Event>) {
        if self.conversation.is_none() && self.captor_won_over().is_some() {
            self.go_free(Freedom::WonOver, events);
        }
    }

    /// What the Pylgrym owes the person `id`, themselves or for a faction
    /// they belong to, in copper.
    pub fn owed_to(&self, id: PersonId) -> u32 {
        let debts = self.debts.iter().filter(|debt| self.collects(id, debt));
        debts.fold(0, |sum, debt| sum.saturating_add(debt.copper))
    }

    fn collects(&self, id: PersonId, debt: &Debt) -> bool {
        match &debt.to {
            Lender::Person(lender) => *lender == id,
            Lender::Faction(faction) => {
                let sheet = self.person(id).and_then(|p| p.sheet.as_ref());
                sheet.is_some_and(|sheet| !sheet.role.is_player() && sheet.belongs_to(faction))
            }
        }
    }

    /// Pays back everything `id` can collect.
    pub(crate) fn repay(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        let copper = self.owed_to(id);
        if copper == 0 {
            return Err(CommandError::NothingOwed);
        }
        let (paid, spent) = self.party_pays(copper);
        if !paid {
            return Err(CommandError::CannotAfford);
        }
        let mut debts = std::mem::take(&mut self.debts);
        debts.retain(|debt| !self.collects(id, debt));
        self.debts = debts;
        let mut events = vec![Event::CoinsPaid { person: id, copper }];
        events.extend(spent);
        Ok(events)
    }

    /// Who holds the party, to go before where: "Robbers hold us".
    /// `whom` is "us" in the journal and "you" on the page.
    fn who_has(&self, whom: &str) -> String {
        let held = self.captivity.as_ref();
        match held.and_then(|held| held.by) {
            Some(by) => format!("{} holds {whom}", person_name(self, by)),
            None => format!("Robbers hold {whom}"),
        }
    }

    fn where_we_are(&self) -> String {
        let site = self
            .party_site
            .filter(|_| self.journey.is_none() && self.off_road.is_none())
            .and_then(|site| self.place(self.party_at)?.site(site));
        match site {
            Some(site) => format!("at {} {}", site.name, self.where_it_ends()),
            None => self.where_it_ends(),
        }
    }

    /// The page the player chooses from while the party is held.
    pub fn captive_page(&self) -> Option<CaptivePage> {
        let held = self.captivity.as_ref()?;
        let now = self.absolute_minute();
        let day = now / DAY - (held.since / DAY).min(now / DAY) + 1;
        let names = |ids: &[PersonId]| {
            let living = ids.iter().filter(|id| self.still_with_us(**id));
            let names: Vec<&str> = living.map(|id| person_name(self, *id)).collect();
            (!names.is_empty()).then(|| list_text(&names))
        };
        let mut lines = vec![format!("{} {}.", self.who_has("you"), self.where_we_are())];
        match &held.sentence {
            Some(sentence) => {
                lines.push(format!("For {}.", self.crimes_text(&sentence.crimes)));
                let ends = held.since + u64::from(sentence.days) * DAY;
                let left = GameMinutes::new(ends.saturating_sub(now) as u32);
                lines.push(format!("Day {day}. You are free in {left}."));
            }
            None => lines.push(format!(
                "Day {day}. Nobody is held past {LONGEST_HELD_DAYS} days."
            )),
        }
        if let Some(with) = names(&held.with) {
            lines.push(format!("Held with you: {with}."));
        }
        if let Some(away) = names(&held.away) {
            lines.push(format!("Got away: {away}."));
        }
        if !self.camp_people().is_empty() {
            lines.push("Your people in the camp will be looking for you.".to_string());
        }
        if held.kind == CaptorKind::Robbers {
            lines.push("They have kept your coins and trade goods.".to_string());
        }
        if !held.taken.is_empty() {
            let mut kept: Vec<&str> = Vec::new();
            for taken in &held.taken {
                if !kept.contains(&taken.item.name.as_str()) {
                    kept.push(&taken.item.name);
                }
            }
            lines.push(format!("Yours again when you leave: {}.", list_text(&kept)));
        }
        if let Some(ransom) = &held.ransom {
            let left = GameMinutes::new(ransom.due.saturating_sub(now) as u32);
            lines.push(format!(
                "Word has gone to {} for {}. Back in {left}.",
                self.lender_name(&ransom.from),
                coins_text(ransom.copper)
            ));
        }
        let spent = (now < held.chosen_until).then(|| "Not again before dawn.".to_string());
        let mut choices = Vec::new();
        if let Some(copper) = self.blood_price() {
            let short = self.purse_in_the_cell() < copper;
            choices.push(CaptiveOption {
                label: format!("Pay the blood price ({})", coins_text(copper)),
                command: Command::Captive(CaptiveChoice::Pay),
                why_not: short.then(|| "The party does not have that.".to_string()),
            });
        }
        if held.ransom.is_none() {
            // PLACEHOLDER: the three quickest.
            for offer in self.ransom_offers().into_iter().take(3) {
                choices.push(CaptiveOption {
                    label: format!(
                        "Send to {} for ransom ({}, {})",
                        self.lender_name(&offer.from),
                        coins_text(offer.copper),
                        offer.time
                    ),
                    command: Command::Captive(CaptiveChoice::Ransom { from: offer.from }),
                    why_not: spent.clone(),
                });
            }
        }
        choices.push(CaptiveOption {
            label: format!(
                "Try to escape tonight ({} in 100)",
                self.escape_odds().unwrap_or(0)
            ),
            command: Command::Captive(CaptiveChoice::Escape),
            why_not: spent.clone(),
        });
        if let Some(by) = self.captor_to_talk_to() {
            choices.push(CaptiveOption {
                label: format!("Talk to {}", person_name(self, by)),
                command: Command::Captive(CaptiveChoice::Talk),
                why_not: spent,
            });
        }
        choices.push(CaptiveOption {
            label: "Wait for morning".to_string(),
            command: Command::Captive(CaptiveChoice::Wait),
            why_not: None,
        });
        Some(CaptivePage {
            title: "Held".to_string(),
            lines,
            choices,
        })
    }
}
