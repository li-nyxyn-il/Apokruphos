//! Gathering supplies for the camp in the wild (Casimir, 27 Dec 2026): wood
//! from whatever burns, food from plants or from an animal that was hunted,
//! and water from a source of it, or out of the sky while it rains.
//!
//! - **Where.** The things gathered from are the props the scatter puts on
//!   the ground ([`crate::scatter`]), open water, and the carcasses of killed
//!   animals ([`Carcass`]). A front end checks that the party stands by them
//!   with [`Bubble::gather`] and [`Bubble::harvest`]; the [`World`], which
//!   has no ground, takes the commands at their word.
//! - **What.** `data/gather.ron` says which prop gives what, how much, how
//!   long it takes and in which seasons, and how soon it gives again.
//!   [`World::gathered`] keeps what was gathered until then.
//! - **Time.** Everyone who goes with the player lends a hand, so more people
//!   are quicker at it. The creatures nearby live on through it, and one may
//!   come at the party ([`Bubble::live`]).
//! - **Room.** Nobody takes more than the party can carry
//!   ([`World::party_load_limit`]). Meat that is left stays on the carcass.

use crate::bubble::{Bubble, BubbleError, WorldGen};
use crate::character::{Item, ItemType};
use crate::chunk::WATER;
use crate::command::{AdvanceKind, Command, CommandError, Event};
use crate::mob::{mob, Carcass};
use crate::space::WorldCell;
use crate::trade::trade_book;
use crate::weather::{climates, Season, SkyState};
use crate::world::World;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The file's name in the data folder.
pub const GATHER_FILE: &str = "gather.ron";

/// How far from the party what it gathers from may be, in cells either way.
pub const GATHER_REACH: i32 = 2;

/// What is gathered for a camp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Supply {
    Food,
    Water,
    Wood,
}

impl Supply {
    /// The kind of item it is in a pack.
    pub fn item_type(self) -> ItemType {
        match self {
            Supply::Food => ItemType::Food,
            Supply::Water => ItemType::Water,
            Supply::Wood => ItemType::Wood,
        }
    }

    /// `count` of it, as merchants sell it.
    fn items(self, count: u32) -> Item {
        let key = match self {
            Supply::Food => "ration",
            Supply::Water => "water",
            Supply::Wood => "firewood",
        };
        let good = trade_book().good(key).expect("merchants sell supplies");
        Item {
            count,
            ..good.item.clone()
        }
    }

    /// `count` of it in words, such as "2 rations".
    pub fn counted(self, count: u32) -> String {
        let one = match self {
            Supply::Food => "ration",
            Supply::Water => "flask",
            Supply::Wood => "bundle",
        };
        format!("{count} {one}{}", if count == 1 { "" } else { "s" })
    }
}

/// One thing a prop gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// The prop's key in the scatter table.
    pub prop: String,
    pub supply: Supply,
    /// What is gathered, such as "pine nuts".
    pub what: String,
    /// What the player does, such as "gather pine nuts".
    pub words: String,
    pub count: u32,
    /// How long it takes one person.
    pub minutes: u32,
    /// When there is any. Empty is all year.
    #[serde(default)]
    pub seasons: Vec<Season>,
    /// Days until the same prop gives again.
    pub regrows: u32,
}

/// Filling flasks at a source of water.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaterRules {
    /// The props that are open water.
    pub open: Vec<String>,
    /// How many days of water the party's flasks hold, for each it feeds.
    pub days: u32,
    pub minutes_each: u32,
}

/// The flasks an hour of rain gives each the party feeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RainRules {
    pub rain: u32,
    pub storm: u32,
}

/// Cutting up a carcass, by one person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButcherRules {
    pub minutes: u32,
    pub minutes_each: u32,
}

/// The whole of `data/gather.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatherBook {
    pub sources: Vec<Source>,
    pub water: WaterRules,
    pub rain: RainRules,
    pub butcher: ButcherRules,
}

/// The game's gathering data.
pub fn gather_book() -> &'static GatherBook {
    static BOOK: OnceLock<GatherBook> = OnceLock::new();
    BOOK.get_or_init(|| {
        GatherBook::parse(include_str!("../../../data/gather.ron"))
            .expect("data/gather.ron is checked by the tests")
    })
}

impl GatherBook {
    /// Reads the file. Refuses a source that gives nothing, gives water
    /// (which `water` is for) or is listed twice, and numbers of 0 where they
    /// would give nothing.
    pub fn parse(text: &str) -> Result<GatherBook, String> {
        let book: GatherBook = ron::from_str(text).map_err(|e| e.to_string())?;
        for (i, source) in book.sources.iter().enumerate() {
            let named = format!("{:?} from \"{}\"", source.supply, source.prop);
            if source.count == 0 || source.minutes == 0 {
                return Err(format!("{named} needs a count and minutes above 0"));
            }
            if source.supply == Supply::Water {
                return Err(format!("{named}: list the prop under water, open"));
            }
            let same = |s: &Source| (&s.prop, s.supply) == (&source.prop, source.supply);
            if book.sources[..i].iter().any(same) {
                return Err(format!("{named} is listed twice"));
            }
        }
        if book.water.days == 0 || book.rain.rain == 0 || book.rain.storm == 0 {
            return Err("water and rain need numbers above 0".to_string());
        }
        Ok(book)
    }

    /// Every prop the file names, for a check against the scatter table.
    pub fn props(&self) -> impl Iterator<Item = &str> {
        let sources = self.sources.iter().map(|source| source.prop.as_str());
        sources.chain(self.water.open.iter().map(String::as_str))
    }

    /// Whether flasks can be filled at the prop called `prop`.
    pub fn is_water(&self, prop: &str) -> bool {
        self.water.open.iter().any(|open| open == prop)
    }
}

/// A prop that was gathered from, until it gives the same again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gathered {
    pub cell: WorldCell,
    pub supply: Supply,
    /// The minute it gives again ([`World::absolute_minute`]).
    pub until: u64,
}

impl World {
    /// What the prop called `prop` on `cell` gives now: of all it has in this
    /// season that was not gathered lately, what the party holds the least
    /// of. Water is [`GatherBook::is_water`].
    pub fn gives(&self, cell: WorldCell, prop: &str) -> Option<&'static Source> {
        self.sources(cell, prop)
            .min_by_key(|source| self.party_holding(source.supply.item_type()))
    }

    /// Everything the prop called `prop` on `cell` gives now.
    fn sources<'a>(
        &'a self,
        cell: WorldCell,
        prop: &'a str,
    ) -> impl Iterator<Item = &'static Source> + 'a {
        let season = Season::of_day(self.date.day_of_year);
        let now = self.absolute_minute();
        let taken = move |supply| {
            let mut gathered = self.gathered.iter().filter(|g| g.until > now);
            gathered.any(|g| (g.cell, g.supply) == (cell, supply))
        };
        let sources = gather_book().sources.iter();
        sources.filter(move |source| {
            source.prop == prop
                && (source.seasons.is_empty() || source.seasons.contains(&season))
                && !taken(source.supply)
        })
    }

    /// How many more flasks the party has for water.
    pub fn empty_flasks(&self) -> u32 {
        let hold = gather_book().water.days.saturating_mul(self.mouths());
        hold.saturating_sub(self.party_holding(ItemType::Water))
    }

    /// Whether rain falls on the party out in the open.
    pub fn rained_on(&self) -> bool {
        self.rain_flasks().is_some()
    }

    /// What an hour of the rain that falls on the party gives each it feeds.
    fn rain_flasks(&self) -> Option<u32> {
        let rain = gather_book().rain;
        match self.party_weather(climates())?.sky {
            _ if !self.in_the_wild() => None,
            SkyState::Rain => Some(rain.rain),
            SkyState::Storm => Some(rain.storm),
            _ => None,
        }
    }

    /// Out of every town, on a road or off it, in camp or not.
    pub fn in_the_wild(&self) -> bool {
        self.journey.is_some() || self.off_road.is_some()
    }

    /// The carcass with this id.
    pub fn carcass(&self, id: u32) -> Option<&Carcass> {
        self.carcasses.iter().find(|carcass| carcass.id == id)
    }

    /// Checks that the party can stop to gather, and how much more it can
    /// carry.
    fn room_to_gather(&self) -> Result<u32, CommandError> {
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        if !self.in_the_wild() {
            return Err(CommandError::NotInTheWild);
        }
        match self.party_load_limit().saturating_sub(self.party_load()) {
            0 => Err(CommandError::NoRoomInPacks),
            room => Ok(room),
        }
    }

    /// `minutes` of one person's work, shared among those who go with the
    /// player.
    fn many_hands(&self, minutes: u32) -> u32 {
        minutes.div_ceil(self.company().going.max(1)).max(1)
    }

    /// Puts what was gathered in the player's pack and lets the time pass.
    fn bring_in(&mut self, supply: Supply, count: u32, minutes: u32, event: Event) -> Vec<Event> {
        if let Some(player) = self.player_id() {
            if let Some(sheet) = self.people[player.index()].sheet.as_mut() {
                sheet.carry(supply.items(count));
            }
        }
        let mut events = vec![event];
        events.extend(self.advance(minutes, AdvanceKind::Spend).events);
        events
    }

    /// [`Command::Gather`].
    pub(crate) fn gather(
        &mut self,
        cell: WorldCell,
        prop: &str,
        supply: Supply,
    ) -> Result<Vec<Event>, CommandError> {
        let room = self.room_to_gather()?;
        let source = self
            .sources(cell, prop)
            .find(|source| source.supply == supply)
            .ok_or(CommandError::NothingToGather)?;
        let now = self.absolute_minute();
        self.gathered.retain(|gathered| gathered.until > now);
        self.gathered.push(Gathered {
            cell,
            supply,
            until: now + u64::from(source.regrows) * u64::from(crate::MINUTES_PER_DAY),
        });
        let count = source.count.min(room);
        let event = Event::Gathered {
            supply,
            what: source.what.clone(),
            count,
        };
        let minutes = self.many_hands(source.minutes);
        Ok(self.bring_in(supply, count, minutes, event))
    }

    /// [`Command::FillFlasks`].
    pub(crate) fn fill_flasks(&mut self) -> Result<Vec<Event>, CommandError> {
        let room = self.room_to_gather()?;
        let count = match self.empty_flasks() {
            0 => return Err(CommandError::FlasksFull),
            empty => empty.min(room),
        };
        let minutes = count.saturating_mul(gather_book().water.minutes_each);
        let event = Event::FlasksFilled { count, rain: false };
        Ok(self.bring_in(Supply::Water, count, self.many_hands(minutes), event))
    }

    /// [`Command::CatchRain`].
    pub(crate) fn catch_rain(&mut self) -> Result<Vec<Event>, CommandError> {
        let room = self.room_to_gather()?;
        let each = self.rain_flasks().ok_or(CommandError::NoRain)?;
        let count = match self.empty_flasks() {
            0 => return Err(CommandError::FlasksFull),
            empty => empty.min(room).min(each.saturating_mul(self.mouths())),
        };
        let event = Event::FlasksFilled { count, rain: true };
        // However many hold out a cloth, it rains no faster.
        Ok(self.bring_in(Supply::Water, count, crate::MINUTES_PER_HOUR, event))
    }

    /// [`Command::Harvest`].
    pub(crate) fn harvest(&mut self, id: u32) -> Result<Vec<Event>, CommandError> {
        let carcass = self.carcass(id).ok_or(CommandError::NoCarcass)?;
        let (mob, left) = (carcass.mob.clone(), carcass.meat_left());
        if left == 0 {
            return Err(CommandError::NoMeat);
        }
        let count = left.min(self.room_to_gather()?);
        for carcass in &mut self.carcasses {
            if carcass.id == id {
                carcass.taken += count;
            }
        }
        let butcher = gather_book().butcher;
        let minutes = butcher.minutes + count.saturating_mul(butcher.minutes_each);
        let event = Event::Harvested {
            carcass: id,
            mob,
            count,
            left: left - count,
        };
        Ok(self.bring_in(Supply::Food, count, self.many_hands(minutes), event))
    }
}

impl Carcass {
    /// How many rations are still on it.
    pub fn meat_left(&self) -> u32 {
        let meat = mob(&self.mob).map_or(0, |def| def.meat);
        meat.saturating_sub(self.taken)
    }
}

/// Something on the ground of a bubble to gather from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Find {
    /// A prop gives this.
    Source(&'static Source),
    /// Flasks can be filled here.
    Water,
}

impl Bubble {
    /// What there is to gather on `cell` now.
    pub fn find_on(&self, world: &World, gen: &WorldGen, cell: WorldCell) -> Option<Find> {
        let (_, flags) = self.cell(cell)?;
        if flags & WATER != 0 {
            return Some(Find::Water);
        }
        let (x, y) = cell.in_chunk();
        let prop = self.chunk(cell)?.prop(x, y)?;
        let prop = &gen.scatter.as_ref()?.props.get(prop)?.key;
        if gather_book().is_water(prop) {
            return Some(Find::Water);
        }
        world.gives(cell, prop).map(Find::Source)
    }

    /// The party gathers what [`Bubble::find_on`] finds on `cell`, within
    /// [`GATHER_REACH`] of it.
    pub fn gather(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        cell: WorldCell,
    ) -> Result<Vec<Event>, BubbleError> {
        self.check_reach(cell)?;
        let command = match self.find_on(world, gen, cell) {
            Some(Find::Water) => Command::FillFlasks,
            Some(Find::Source(source)) => Command::Gather {
                cell,
                prop: source.prop.clone(),
                supply: source.supply,
            },
            None => return Err(BubbleError::Refused(CommandError::NothingToGather)),
        };
        self.spend_time_on(world, gen, command)
    }

    /// The party catches rain where it stands.
    pub fn catch_rain(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
    ) -> Result<Vec<Event>, BubbleError> {
        self.spend_time_on(world, gen, Command::CatchRain)
    }

    /// The party cuts up the carcass `id`, within [`GATHER_REACH`] of it.
    pub fn harvest(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        id: u32,
    ) -> Result<Vec<Event>, BubbleError> {
        let carcass = world
            .carcass(id)
            .ok_or(BubbleError::Refused(CommandError::NoCarcass))?;
        self.check_reach(carcass.cell.ok_or(BubbleError::OutOfReach)?)?;
        self.spend_time_on(world, gen, Command::Harvest { carcass: id })
    }

    fn check_reach(&self, cell: WorldCell) -> Result<(), BubbleError> {
        let far = (cell.x - self.party.x)
            .abs()
            .max((cell.y - self.party.y).abs());
        if far > GATHER_REACH {
            return Err(BubbleError::OutOfReach);
        }
        Ok(())
    }

    /// Does `command`, and lets the creatures live through the time it took.
    fn spend_time_on(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        command: Command,
    ) -> Result<Vec<Event>, BubbleError> {
        let before = world.absolute_minute();
        let mut events = world.apply(command).map_err(BubbleError::Refused)?;
        let minutes = (world.absolute_minute() - before) as u32;
        let quarters = minutes.saturating_mul(crate::offroad::QUARTERS_PER_MINUTE);
        events.extend(self.pass_time(world, gen, quarters)?);
        Ok(events)
    }
}
