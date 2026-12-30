//! Goods, prices and merchants: the trade data, and what a deal costs
//! (Notion, "Merchants and Trade (Design)", plan track Q1).
//!
//! `data/trade.ron` says what can be traded, where each good is cheap or
//! dear, and what each merchant deals in. It is built into the game, as the
//! species are, and is never saved: a save keeps only how far each stall is
//! from full ([`Stall`]), so a save from before there was trade has every
//! stall full. Deals are made with [`crate::Command::Trade`], and
//! [`crate::World::trade_view`] is what a trade screen shows.
//!
//! All sums are in whole copper. What a merchant asks is rounded up and what
//! they pay is rounded down, for each single good, so the price shown beside
//! a good is exactly what one of it costs.

use crate::calendar::WEEKDAYS;
use crate::character::{Item, ItemType};
use crate::world::World;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// The trade data, beside `world/` in the data folder.
pub const TRADE_FILE: &str = "trade.ron";
/// Game minutes it takes to close a deal.
pub const DEAL_MINUTES: u32 = 15;
/// The hour stalls open. PLACEHOLDER.
pub const STALLS_OPEN: u32 = 6;
/// The hour stalls shut. PLACEHOLDER.
pub const STALLS_SHUT: u32 = 20;
/// Days an empty stall takes to fill: a tenth of the full amount each day.
pub const REFILL_DAYS: u32 = 10;
/// The most a merchant's regard adds to a price or takes off it, in
/// hundredths. PLACEHOLDER.
pub const REGARD_RANGE: u32 = 10;

/// What a place's word for a good does to its price.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlacePrice {
    Cheap,
    #[default]
    Usual,
    Dear,
}

impl PlacePrice {
    pub fn name(self) -> &'static str {
        match self {
            PlacePrice::Cheap => "cheap",
            PlacePrice::Usual => "usual",
            PlacePrice::Dear => "dear",
        }
    }

    /// As a line on a trade screen says it.
    pub fn in_words(self) -> &'static str {
        match self {
            PlacePrice::Cheap => "cheap here",
            PlacePrice::Usual => "usual price",
            PlacePrice::Dear => "dear here",
        }
    }

    /// The price here in hundredths of the base price. PLACEHOLDER.
    pub fn percent(self) -> u32 {
        match self {
            PlacePrice::Cheap => 75,
            PlacePrice::Usual => 100,
            PlacePrice::Dear => 150,
        }
    }
}

/// What the regard of `who` ([`regard_percent`]) does to their prices.
/// `None` when it does nothing.
pub fn regard_words(who: &str, percent: u32) -> Option<String> {
    match percent {
        100 => None,
        0..100 => Some(format!("{who} likes you: {}% off.", 100 - percent)),
        _ => Some(format!("{who} does not like you: {}% more.", percent - 100)),
    }
}

/// What a merchant of this friendliness asks, in hundredths of the price: 90
/// from the best of friends, 100 at 50, and 110 from someone who can hardly
/// stand the player. What they pay moves the other way.
pub fn regard_percent(friendliness: u32) -> u32 {
    100 + REGARD_RANGE - friendliness.min(100) * REGARD_RANGE / 50
}

/// What a merchant asks for one good, rounded up and never under 1.
pub fn asking_price(base: u32, place: PlacePrice, friendliness: u32) -> u32 {
    let full =
        u64::from(base) * u64::from(place.percent()) * u64::from(regard_percent(friendliness));
    u32::try_from(full.div_ceil(100 * 100))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// What a merchant pays for one good: half its price here, rounded down.
/// Zero means it is not worth a copper to them.
pub fn paying_price(base: u32, place: PlacePrice, friendliness: u32) -> u32 {
    let regard = 200 - regard_percent(friendliness);
    let full = u64::from(base) * u64::from(place.percent()) * u64::from(regard);
    u32::try_from(full / (2 * 100 * 100)).unwrap_or(u32::MAX)
}

/// Something that can be traded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Good {
    pub key: String,
    /// What a merchant calls one.
    pub label: String,
    /// One of it. Its value is the base price.
    pub item: Item,
    /// For a weapon that people go about with, what `data/arms.ron` calls its
    /// kind. The goods of one kind differ by [`Item::rarity`], one of each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<String>,
    /// Set for what a stable sells, which goes in nobody's pack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable: Option<StableGood>,
}

/// What a stable sells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StableGood {
    /// An animal of this species, full grown and broken in. The party sells
    /// its own one by one, each under the good's key, `/` and its name.
    Animal(crate::mob::MobId),
    Wagon,
}

impl Good {
    pub fn base_price(&self) -> u32 {
        self.item.value
    }

    /// True when `item` is this good and may be sold.
    pub fn is(&self, item: &Item) -> bool {
        self.stable.is_none() && !item.story && self.item.is_kind_of(item)
    }
}

/// Which goods are cheap and which are dear in one place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacePrices {
    pub place: String,
    #[serde(default)]
    pub cheap: Vec<String>,
    #[serde(default)]
    pub dear: Vec<String>,
}

/// The weekday on which no stall opens in a region.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestDay {
    pub region: String,
    /// One of [`WEEKDAYS`].
    pub weekday: String,
}

/// Someone who trades.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merchant {
    /// Their key among the people.
    pub person: String,
    /// The key of the site they trade at, in whatever place they are. `None`
    /// for one who trades wherever they are met, at any hour of any day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stall: Option<String>,
    /// The copper a full purse holds.
    pub purse: u32,
    /// What they deal in, and how many a full stall holds. Zero is something
    /// they buy but do not usually have.
    pub stock: BTreeMap<String, u32>,
    /// What they pay, as a percentage of the base price, when it is not the
    /// usual half. It is then the same wherever they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pays: Option<u32>,
}

/// The size of company the stock in the data is for. PLACEHOLDER.
pub const STOCKED_FOR: u32 = 4;

impl Merchant {
    /// The merchant with what a company of `people` needs of them: word goes
    /// ahead of a large one, and there is more food, water, wood and tents to
    /// be had by as many times as it is larger than [`STOCKED_FOR`], and more
    /// wagons and oxen for each wagon it needs.
    pub fn stocked_for(&self, people: u32) -> Merchant {
        let stores = people.div_ceil(STOCKED_FOR).max(1);
        let train = crate::provisions::wagons_needed(people).max(1);
        let mut merchant = self.clone();
        for (key, full) in &mut merchant.stock {
            let Some(good) = trade_book().good(key) else {
                continue;
            };
            let times = match &good.stable {
                Some(StableGood::Wagon) => train,
                Some(StableGood::Animal(kind)) if kind.as_str() == crate::mob::OX => train,
                Some(StableGood::Animal(_)) => 1,
                None if key == crate::provisions::TENT => stores,
                None => match good.item.item_type {
                    ItemType::Food | ItemType::Water | ItemType::Wood => stores,
                    _ => 1,
                },
            };
            *full = full.saturating_mul(times);
        }
        merchant
    }
}

/// The whole of `data/trade.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeBook {
    pub goods: Vec<Good>,
    pub places: Vec<PlacePrices>,
    #[serde(default)]
    pub rest_days: Vec<RestDay>,
    pub merchants: Vec<Merchant>,
    /// The roads caravans go ([`crate::caravan`]).
    #[serde(default)]
    pub caravans: Vec<crate::caravan::CaravanLine>,
}

/// The game's trade data.
pub fn trade_book() -> &'static TradeBook {
    static BOOK: OnceLock<TradeBook> = OnceLock::new();
    BOOK.get_or_init(|| {
        TradeBook::parse(include_str!("../../../data/trade.ron"))
            .expect("data/trade.ron is checked by the tests")
    })
}

impl TradeBook {
    pub fn parse(text: &str) -> Result<TradeBook, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    pub fn good(&self, key: &str) -> Option<&Good> {
        self.goods.iter().find(|good| good.key == key)
    }

    /// The good this item is, if it is one that may be sold.
    pub fn good_of(&self, item: &Item) -> Option<&Good> {
        self.goods.iter().find(|good| good.is(item))
    }

    pub fn merchant(&self, person: &str) -> Option<&Merchant> {
        self.merchants.iter().find(|m| m.person == person)
    }

    /// Whether `good` is cheap, usual or dear in `place`, both by key.
    pub fn place_price(&self, place: &str, good: &str) -> PlacePrice {
        let named = |goods: &[String]| goods.iter().any(|key| key == good);
        match self.places.iter().find(|p| p.place == place) {
            Some(prices) if named(&prices.cheap) => PlacePrice::Cheap,
            Some(prices) if named(&prices.dear) => PlacePrice::Dear,
            _ => PlacePrice::Usual,
        }
    }

    /// The weekday no stall opens in `region`, if it keeps one.
    pub fn rest_day(&self, region: &str) -> Option<&str> {
        self.rest_days
            .iter()
            .find(|rest| rest.region == region)
            .map(|rest| rest.weekday.as_str())
    }

    /// What is wrong with the data, for `check-data`: keys that repeat or
    /// name nothing in `world`, goods with no price, and merchants who are
    /// never at their stall.
    pub fn problems(&self, world: &World) -> Vec<String> {
        let mut problems = Vec::new();
        let mut keys = BTreeSet::new();
        for (index, good) in self.goods.iter().enumerate() {
            let key = &good.key;
            if !keys.insert(key.as_str()) {
                problems.push(format!("the good \"{key}\" is listed twice"));
            }
            if good.label.trim().is_empty() {
                problems.push(format!("the good \"{key}\" has no label"));
            }
            if good.base_price() == 0 {
                problems.push(format!("the good \"{key}\" has no price"));
            }
            match &good.stable {
                Some(StableGood::Animal(id)) => match crate::mob::mob(id) {
                    Some(def) if def.family == crate::mob::Family::WorkingAnimal => {}
                    _ => problems.push(format!("the good \"{key}\" is no working animal")),
                },
                Some(StableGood::Wagon) | None => {}
            }
            if key.contains('/') {
                problems.push(format!("the good \"{key}\" has a / in its key"));
            }
            if good.item.count != 1 {
                problems.push(format!("the good \"{key}\" must be one item"));
            }
            if good.item.story {
                problems.push(format!("the good \"{key}\" is marked as a story item"));
            }
            if good.item.item_type.coin_value().is_some() {
                problems.push(format!("the good \"{key}\" is a coin"));
            }
            if self.goods[..index]
                .iter()
                .any(|other| other.item.is_kind_of(&good.item))
            {
                problems.push(format!("the good \"{key}\" is the same item as another"));
            }
        }
        let known = |owner: &str, goods: &mut dyn Iterator<Item = &String>| -> Vec<String> {
            goods
                .filter(|key| !keys.contains(key.as_str()))
                .map(|key| format!("{owner} names the good \"{key}\", which is not listed"))
                .collect()
        };
        let mut seen = BTreeSet::new();
        for prices in &self.places {
            let place = &prices.place;
            if !seen.insert(place.as_str()) {
                problems.push(format!("the place \"{place}\" is listed twice"));
            }
            if !world.places.iter().any(|p| &p.key == place) {
                problems.push(format!("there is no place \"{place}\""));
            }
            problems.extend(known(
                &format!("the place \"{place}\""),
                &mut prices.cheap.iter().chain(&prices.dear),
            ));
            for good in prices.cheap.iter().filter(|g| prices.dear.contains(g)) {
                problems.push(format!("\"{good}\" is both cheap and dear in \"{place}\""));
            }
        }
        for rest in &self.rest_days {
            if !world.regions.iter().any(|r| r.key.key() == rest.region) {
                problems.push(format!("there is no region \"{}\"", rest.region));
            }
            if !WEEKDAYS.contains(&rest.weekday.as_str()) {
                problems.push(format!("there is no weekday \"{}\"", rest.weekday));
            }
        }
        for (index, line) in self.caravans.iter().enumerate() {
            let name = format!("the caravan from \"{}\" to \"{}\"", line.from, line.to);
            if line.day >= crate::caravan::CARAVAN_DAYS {
                problems.push(format!("{name} leaves on a day that never comes"));
            }
            let same = |other: &&crate::caravan::CaravanLine| {
                (&other.from, &other.to) == (&line.from, &line.to)
            };
            if self.caravans[..index].iter().any(|other| same(&other)) {
                problems.push(format!("{name} is listed twice"));
            }
            let (Some(from), Some(to)) = (world.find_place(&line.from), world.find_place(&line.to))
            else {
                problems.push(format!("{name} names a place there is none of"));
                continue;
            };
            if world.shortest_route(from, to).is_none() {
                problems.push(format!("{name} has no road to go by"));
            }
            let cut = |stop: &crate::PlaceId| {
                let grid = world.place(*stop).and_then(|place| place.grid.as_ref());
                grid.is_some_and(|grid| grid.cliff.is_some())
            };
            let way = world.shortest_route(from, to);
            if way.is_some_and(|way| way.stops.iter().any(|stop| *stop != to && cut(stop))) {
                problems.push(format!("{name} would have to pass a cliff"));
            }
            let trades_there = |merchant: &Merchant| {
                world
                    .people
                    .iter()
                    .filter(|person| person.key == merchant.person)
                    .any(|person| {
                        let spans = &person.schedule.spans;
                        person.at == from || spans.iter().any(|s| s.whereabouts.place == from)
                    })
            };
            if !self.merchants.iter().any(trades_there) {
                problems.push(format!("{name} has no merchant to ask about it"));
            }
        }
        let mut seen = BTreeSet::new();
        for merchant in &self.merchants {
            let key = &merchant.person;
            if !seen.insert(key.as_str()) {
                problems.push(format!("the merchant \"{key}\" is listed twice"));
            }
            problems.extend(known(
                &format!("the merchant \"{key}\""),
                &mut merchant.stock.keys(),
            ));
            match world.people.iter().find(|p| &p.key == key) {
                None => problems.push(format!("there is no person \"{key}\" to be a merchant")),
                Some(person) if person.sheet.is_none() => {
                    problems.push(format!("the merchant \"{key}\" has no sheet"));
                }
                Some(person) => {
                    let spans = person
                        .schedule
                        .spans
                        .iter()
                        .map(|s| (s.whereabouts.place, s.whereabouts.site));
                    let post = person
                        .schedule
                        .spans
                        .is_empty()
                        .then_some((person.at, person.site));
                    let Some(stall) = &merchant.stall else {
                        continue;
                    };
                    let keeps_stall = spans.chain(post).any(|(place, site)| {
                        site.and_then(|site| world.place(place)?.site(site))
                            .is_some_and(|site| &site.key == stall)
                    });
                    if !keeps_stall {
                        problems.push(format!(
                            "the merchant \"{key}\" is never at a site called \"{stall}\""
                        ));
                    }
                }
            }
        }
        problems
    }
}

/// What a merchant had after their last deal. Goods and coins are held in
/// tenths, so that a tenth of a full stall coming back each day is exact
/// however few it holds and however often someone trades.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stall {
    /// The day of the last deal, counted from day 0 of year 0.
    pub day: u64,
    /// Tenths of a copper.
    pub purse: u64,
    /// Tenths of each good, by key. A good not here is at its full amount.
    #[serde(default)]
    pub stock: BTreeMap<String, u64>,
}

const TENTHS: u64 = REFILL_DAYS as u64;

impl Stall {
    /// A stall with everything `merchant` keeps.
    pub fn full(merchant: &Merchant, day: u64) -> Stall {
        Stall {
            day,
            purse: u64::from(merchant.purse) * TENTHS,
            stock: merchant
                .stock
                .iter()
                .map(|(good, full)| (good.clone(), u64::from(*full) * TENTHS))
                .collect(),
        }
    }

    /// The stall as it is on `day`: what was short has come back by a tenth
    /// of the full amount a day, and what was over has gone at the same rate
    /// (at least one a day), sold on to others.
    pub fn on(&self, merchant: &Merchant, day: u64) -> Stall {
        let days = day.saturating_sub(self.day);
        let settle = |held: u64, full: u32| {
            let target = u64::from(full) * TENTHS;
            if held < target {
                held.saturating_add(days.saturating_mul(u64::from(full)))
                    .min(target)
            } else {
                let daily = u64::from(full).max(TENTHS);
                held.saturating_sub(days.saturating_mul(daily)).max(target)
            }
        };
        Stall {
            // A clock set back never makes a stall wait longer to fill.
            day,
            purse: settle(self.purse, merchant.purse),
            stock: merchant
                .stock
                .iter()
                .map(|(good, &full)| {
                    let held = self.stock.get(good).copied();
                    let held = held.unwrap_or(u64::from(full) * TENTHS);
                    (good.clone(), settle(held, full))
                })
                .collect(),
        }
    }

    /// Whole copper in the purse.
    pub fn copper(&self) -> u32 {
        u32::try_from(self.purse / TENTHS).unwrap_or(u32::MAX)
    }

    /// How many whole `good`s are for sale.
    pub fn left(&self, good: &str) -> u32 {
        let held = self.stock.get(good).copied().unwrap_or(0);
        u32::try_from(held / TENTHS).unwrap_or(u32::MAX)
    }

    pub(crate) fn add(&mut self, good: &str, count: u32) {
        let held = self.stock.entry(good.to_string()).or_default();
        *held = held.saturating_add(u64::from(count) * TENTHS);
    }

    pub(crate) fn take(&mut self, good: &str, count: u32) {
        let held = self.stock.entry(good.to_string()).or_default();
        *held = held.saturating_sub(u64::from(count) * TENTHS);
    }

    pub(crate) fn add_copper(&mut self, copper: u32) {
        self.purse = self.purse.saturating_add(u64::from(copper) * TENTHS);
    }

    pub(crate) fn take_copper(&mut self, copper: u32) {
        self.purse = self.purse.saturating_sub(u64::from(copper) * TENTHS);
    }
}

/// Why a merchant's stall is shut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShutWhy {
    /// They are here, but not at the place they trade.
    AwayFromStall,
    Night,
    RestDay,
}

impl std::fmt::Display for ShutWhy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShutWhy::AwayFromStall => write!(f, "they are not at their stall"),
            ShutWhy::Night => write!(
                f,
                "the stalls are shut until morning; they open from {STALLS_OPEN}:00 to {STALLS_SHUT}:00"
            ),
            ShutWhy::RestDay => write!(f, "it is the day of rest, and nobody trades"),
        }
    }
}

/// One line of what a merchant has for sale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ware {
    /// The good's key, which [`crate::Command::Trade`] names it by.
    pub good: String,
    pub label: String,
    /// What one costs, in copper.
    pub price: u32,
    /// How many are left.
    pub left: u32,
    pub here: PlacePrice,
}

/// What a merchant says to one of the party's stacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// They pay `price` for each. `good` is its key.
    Pays {
        good: String,
        price: u32,
    },
    /// They deal in it, but one is not worth a copper to them.
    NotWorthACopper,
    DoesNotDealIn,
    /// It has a part in a story.
    NotForSale,
}

impl std::fmt::Display for Offer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Offer::Pays { price, .. } => write!(f, "pays {price} each"),
            Offer::NotWorthACopper => write!(f, "not worth a copper here"),
            Offer::DoesNotDealIn => write!(f, "does not deal in this"),
            Offer::NotForSale => write!(f, "not for sale"),
        }
    }
}

/// One line of what the party could sell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackLine {
    pub name: String,
    pub count: u32,
    pub offer: Offer,
    /// False for an animal or a wagon, which cannot be dropped.
    pub packed: bool,
}

/// Everything a trade screen shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeView {
    /// What the merchant sells, in the order of the data. A good they deal
    /// in and have none of is here with none left when they usually keep it.
    pub wares: Vec<Ware>,
    /// What the whole party carries, coins left out.
    pub pack: Vec<PackLine>,
    /// What the merchant asks in hundredths of the price, for how they
    /// regard the player ([`regard_percent`]).
    pub regard: u32,
    /// The copper the merchant can pay out.
    pub merchant_purse: u32,
    /// What the party's coins are worth, in copper.
    pub party_purse: u32,
}

/// True for the coins, which are what trade is paid in.
pub(crate) fn is_coin(item: &Item) -> bool {
    ItemType::COINS.contains(&item.item_type)
}
