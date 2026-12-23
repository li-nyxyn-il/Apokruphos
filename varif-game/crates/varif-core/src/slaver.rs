//! Selling a captive (Death and Capture design, step S8; approved, Casimir,
//! 22 Dec 2026).
//!
//! The player finds a slaver, stands in front of them with a captive and says
//! it. There is no button and no list: people are never goods
//! ([`crate::trade`]), and what is sold here is never an [`Item`].
//! [`crate::Action::SellCaptive`] is a line in a talk with someone whose
//! people file says `slaver`, and it is a grave act, so the player is asked
//! again first.
//!
//! It pays less than a ransom and costs far more: a feared tale, the regard
//! of every companion, the grievance of the captive's own people and the
//! favor of the Jhaspyr. The town's law records nothing, as the trade is
//! legal.
//!
//! Whoever is sold stays a person ([`crate::Person::sold`]). For
//! [`BUY_BACK_DAYS`] the slaver gives them back for twice the price, and they
//! go home free. After that they are out of reach, though not dead.
//!
//! [`Item`]: crate::Item

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::captives::YOUNGEST_CAPTIVE;
use crate::command::{CommandError, Event};
use crate::crime::CrimeReport;
use crate::faction::{FactionId, FactionKind};
use crate::ids::PersonId;
use crate::mythos::{Tone, MAX_TALE_SIZE};
use crate::quest::QuestState;
use crate::world::World;
use crate::{ItemType, MINUTES_PER_DAY};

/// What a slaver pays, in silver, and in gold for one of a Line.
pub const SALE_SILVER: u32 = 5;
pub const SALE_LINE_GOLD: u32 = 1;
/// How many times the price it takes to have someone back.
pub const BUY_BACK_TIMES: u32 = 2;
/// How long they can be bought back.
pub const BUY_BACK_DAYS: u32 = 10;
/// How much worse every companion thinks of the player for it.
pub const SALE_REGARD: u32 = 15;
/// A companion whose attitude was already under this leaves that night.
/// PLACEHOLDER.
pub const LEAVES_UNDER: u32 = 40;
/// The size of the tale: a county's, or all the Neck's for one of a Line.
pub const SALE_TALE_SIZE: u32 = 2;
/// The grave act, in `data/beyonds.ron`.
pub const KEEP_IN_BONDAGE: &str = "keep-in-bondage";
/// What their own people hold it as heavy as.
const AS_HEAVY_AS: &str = "assault";

/// How someone was sold ([`crate::Person::sold`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sold {
    pub to: PersonId,
    /// The minute, as [`World::absolute_minute`] counts them.
    pub since: u64,
    /// What the slaver gave, in copper.
    pub copper: u32,
    /// They were kept out of every town already, as a robber is.
    #[serde(default)]
    pub from_the_road: bool,
    /// The quests that closed without them, as they stood, to go on with if
    /// they are bought back.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quests: BTreeMap<String, QuestState>,
}

impl World {
    /// Whether they are dead or sold, and nothing can go on with them.
    pub(crate) fn is_lost(&self, id: PersonId) -> bool {
        let person = self.person(id);
        person.is_some_and(|person| person.dead || person.sold.is_some())
    }

    fn is_slaver(&self, id: PersonId) -> bool {
        let person = self.person(id);
        person.is_some_and(|person| person.slaver && !person.dead && !person.in_party)
    }

    /// The factions of `id` that would hold selling them against the player:
    /// their own, but no county, as the law has nothing against it.
    fn wronged_by_the_sale(&self, id: PersonId) -> Vec<(FactionId, Option<crate::RoleId>, u32)> {
        let theirs = self.recording_factions(Some(id), None).into_iter();
        theirs
            .filter(|(faction, ..)| {
                let kind = self.faction(faction).map(|f| f.kind);
                *faction != FactionId::PLAYER
                    && *faction != FactionId::BANDIT
                    && kind != Some(FactionKind::County)
            })
            .collect()
    }

    fn is_of_a_line(&self, id: PersonId) -> bool {
        let line = |faction: &FactionId| {
            let faction = self.faction(faction);
            faction.is_some_and(|f| f.kind == FactionKind::Line)
        };
        let theirs = self.recording_factions(Some(id), None);
        theirs.iter().any(|(faction, ..)| line(faction))
    }

    /// What `slaver` would give for the captive `id`, in copper. `None` when
    /// they are not the party's to sell, or nobody a slaver takes.
    pub fn sale_price(&self, slaver: PersonId, id: PersonId) -> Option<u32> {
        let person = self.person(id).filter(|person| person.captive.is_some())?;
        let sheet = person.sheet.as_ref()?;
        // Nobody the story cannot lose. The rest cannot be captives to begin
        // with, and are refused again here.
        let refused = self.is_essential(id) || person.in_party || sheet.age < YOUNGEST_CAPTIVE;
        if refused || !self.is_slaver(slaver) {
            return None;
        }
        Some(self.worth_to_a_slaver(id))
    }

    fn worth_to_a_slaver(&self, id: PersonId) -> u32 {
        let (coin, n) = if self.is_of_a_line(id) {
            (ItemType::Gold, SALE_LINE_GOLD)
        } else {
            (ItemType::Silver, SALE_SILVER)
        };
        coin.coin_value().unwrap_or_default() * n
    }

    /// The captives `slaver` would take, and what they give for each.
    pub(crate) fn sales(&self, slaver: PersonId) -> Vec<(PersonId, u32)> {
        let priced = |id| Some((id, self.sale_price(slaver, id)?));
        self.captives().into_iter().filter_map(priced).collect()
    }

    /// Everyone sold to `slaver` who can still be had back, and the price.
    pub fn buy_backs(&self, slaver: PersonId) -> Vec<(PersonId, u32)> {
        if !self.is_slaver(slaver) {
            return Vec::new();
        }
        let now = self.absolute_minute();
        let within = u64::from(BUY_BACK_DAYS) * u64::from(MINUTES_PER_DAY);
        let people = self.people.iter().enumerate();
        people
            .filter_map(|(i, person)| {
                let sold = person.sold.as_ref()?;
                let here = sold.to == slaver && now.saturating_sub(sold.since) < within;
                here.then(|| (PersonId(i as u32), sold.copper * BUY_BACK_TIMES))
            })
            .collect()
    }

    /// See [`crate::Action::SellCaptive`].
    pub(crate) fn sell_captive(
        &mut self,
        slaver: PersonId,
        key: &str,
    ) -> Result<Vec<Event>, CommandError> {
        let id = self.person_by_key(key).ok_or(CommandError::NotACaptive)?;
        let price = self.sale_price(slaver, id);
        price.ok_or(CommandError::NotForSale)?;
        Ok(self.sell(slaver, id))
    }

    /// Sells `id` to the first slaver there is, wherever both are. For the
    /// dev menu.
    pub(crate) fn sell_to_someone(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        let everyone = (0..self.people.len() as u32).map(PersonId);
        let slaver = everyone.into_iter().find(|id| self.is_slaver(*id));
        let slaver = slaver.ok_or(CommandError::NotForSale)?;
        self.can_take_captive(id).or_else(|error| match error {
            CommandError::NobodyToGuard => Ok(id),
            other => Err(other),
        })?;
        if self.is_essential(id) || id == slaver {
            return Err(CommandError::NotForSale);
        }
        Ok(self.sell(slaver, id))
    }

    fn sell(&mut self, slaver: PersonId, id: PersonId) -> Vec<Event> {
        let copper = self.worth_to_a_slaver(id);
        let size = if self.is_of_a_line(id) {
            MAX_TALE_SIZE
        } else {
            SALE_TALE_SIZE
        };
        let wronged = self.wronged_by_the_sale(id);
        let since = self.absolute_minute();
        let person = &mut self.people[id.index()];
        person.captive = None;
        person.recruitable = false;
        let from_the_road = std::mem::replace(&mut person.out_of_sight, true);
        person.sold = Some(Sold {
            to: slaver,
            since,
            copper,
            from_the_road,
            quests: BTreeMap::new(),
        });
        let name = person.name.clone();
        for band in &mut self.bands {
            band.people.retain(|other| *other != id);
        }
        self.pay_the_player(copper);
        let mut events = vec![Event::Sold {
            person: id,
            to: slaver,
            copper,
        }];
        // PLACEHOLDER words.
        let text = format!("sold {name} to a slaver");
        let tale = format!("sold-{}", self.people[id.index()].key);
        events.extend(self.start_tale(&tale, &text, self.party_at, Tone::Feared, size));
        for companion in self.party_members() {
            let standing = self.standing(companion).map(|s| s.attitude);
            if standing.is_some_and(|attitude| attitude < LEAVES_UNDER) {
                self.people[companion.index()].leaving = true;
            }
            events.extend(self.regard(companion, -i64::from(SALE_REGARD)));
        }
        if let Some(offender) = self.player_id() {
            let report = CrimeReport {
                kind: AS_HEAVY_AS.to_string(),
                offender,
                victim: Some(id),
                place: Some(self.party_at),
            };
            let before = self.crimes.len();
            events.extend(self.record_crime_with(report, wronged).unwrap_or_default());
            // Their people hold it against the player. The law never does.
            for record in &mut self.crimes[before..] {
                record.served = true;
            }
        }
        events
    }

    /// See [`crate::Action::BuyBack`].
    pub(crate) fn buy_back(
        &mut self,
        slaver: PersonId,
        key: &str,
    ) -> Result<Vec<Event>, CommandError> {
        let id = self.person_by_key(key).ok_or(CommandError::OutOfReach)?;
        let price = self.buy_backs(slaver).into_iter().find(|(p, _)| *p == id);
        let (_, copper) = price.ok_or(CommandError::OutOfReach)?;
        let (paid, spent) = self.party_pays(copper);
        if !paid {
            return Err(CommandError::CannotAfford);
        }
        let sold = self.people[id.index()].sold.take();
        let sold = sold.ok_or(CommandError::OutOfReach)?;
        self.people[id.index()].out_of_sight = sold.from_the_road;
        let mut events: Vec<Event> = vec![Event::BoughtBack {
            person: id,
            from: slaver,
            copper,
        }];
        events.extend(spent);
        if !sold.from_the_road {
            self.sent_home(id);
        }
        for (quest, state) in sold.quests {
            events.extend(self.reopen_quest(&quest, state));
        }
        Ok(events)
    }

    /// Companions who would not stay with someone who sells people are gone
    /// in the morning.
    pub(crate) fn walk_out(&mut self, events: &mut Vec<Event>) {
        for id in self.party_members() {
            if !std::mem::take(&mut self.people[id.index()].leaving) {
                continue;
            }
            if let Ok(gone) = self.dismiss(id) {
                events.push(Event::WalkedOut { person: id });
                events.extend(gone);
            }
        }
    }
}
