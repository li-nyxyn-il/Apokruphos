//! Tales and Mythos (levelling, step R6): what people who have never met the
//! player have heard.
//!
//! A [`Tale`] is something the player did that people repeat. It travels the
//! roads from where it happened, a day's ride each day, so a town knows only
//! the tales that have had time to reach it. Where a tale has got to is
//! worked out from the road and the date each time it is asked, and never
//! written down, so waiting and jumping the clock come to the same thing.
//!
//! What a town knows makes a **Mythos Level** from 0 to 5 there, honoured or
//! feared by which of the two weighs more. It moves how a stranger first sees
//! the player, once, when they meet ([`World::first_meeting`]), and it makes
//! robbers easier to break.

use crate::calendar::Date;
use crate::character::{Role, MAX_ATTITUDE};
use crate::combat::Archetype;
use crate::command::Event;
use crate::ids::{PersonId, PlaceId};
use crate::units::{Distance, GameMinutes, Terrain, TravelMode};
use crate::world::{PlaceKind, World};
use serde::{Deserialize, Serialize};

/// The total size of tales each Mythos Level takes, from level 0.
/// PLACEHOLDER.
pub const MYTHOS_STEPS: [u32; 6] = [0, 2, 6, 12, 20, 30];
/// The biggest a tale can be: one for all the Neck.
pub const MAX_TALE_SIZE: u32 = 3;
/// How long a rider carrying a tale is in the saddle each day. PLACEHOLDER.
pub const TALE_HOURS_A_DAY: u32 = 8;
/// How much each level known in a town moves a stranger's first attitude.
pub const MYTHOS_ATTITUDE: u32 = 2;
/// How much morale a robber loses for each level the player is feared at.
/// PLACEHOLDER.
pub const FEARED_MORALE: i32 = 5;

/// How people tell a tale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Tone {
    Honoured,
    Feared,
}

impl Tone {
    pub const ALL: [Tone; 2] = [Tone::Honoured, Tone::Feared];

    pub fn name(self) -> &'static str {
        match self {
            Tone::Honoured => "honoured",
            Tone::Feared => "feared",
        }
    }
}

/// Something the player did that people repeat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tale {
    /// Names it for a condition to ask about. A tale is told once: a second
    /// with the same key changes nothing.
    pub key: String,
    /// What the player did, to follow "You": "beat bandits near Yhlgrym".
    pub text: String,
    /// Where it happened, and spreads from.
    pub at: PlaceId,
    pub on: Date,
    pub tone: Tone,
    /// 1 for something a town talks about, 2 for a county, 3 for all the
    /// Neck.
    pub size: u32,
}

/// What a set of tales makes of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mythos {
    /// From 0 to 5 ([`MYTHOS_STEPS`]).
    pub level: u32,
    /// The sizes of the tales added up.
    pub total: u32,
    /// Which kind of tale weighs more. `None` when neither does.
    pub tone: Option<Tone>,
}

/// What people call someone at a Mythos Level.
pub fn mythos_name(level: u32) -> &'static str {
    match level {
        0 => "A stranger",
        1 => "Talked about",
        2 => "Known",
        3 => "Renowned",
        4 => "Storied",
        _ => "Mythic",
    }
}

/// How far a tale gets in a day.
pub fn tale_day() -> Distance {
    TravelMode::Horse.distance_in(Terrain::Road, GameMinutes::from_hours(TALE_HOURS_A_DAY))
}

fn weigh<'a>(tales: impl Iterator<Item = &'a Tale>) -> Mythos {
    let (mut honoured, mut feared) = (0u32, 0u32);
    for tale in tales {
        match tale.tone {
            Tone::Honoured => honoured += tale.size,
            Tone::Feared => feared += tale.size,
        }
    }
    let total = honoured + feared;
    let reached = MYTHOS_STEPS.iter().filter(|&&step| total >= step).count();
    Mythos {
        level: reached as u32 - 1,
        total,
        tone: match honoured.cmp(&feared) {
            std::cmp::Ordering::Greater => Some(Tone::Honoured),
            std::cmp::Ordering::Less => Some(Tone::Feared),
            std::cmp::Ordering::Equal => None,
        },
    }
}

impl World {
    /// The player's Mythos Level: all their tales together, wherever they
    /// have got to.
    pub fn mythos(&self) -> Mythos {
        weigh(self.tales.iter())
    }

    /// What the people of `place` make of the player, from the tales that
    /// have reached them.
    pub fn mythos_at(&self, place: PlaceId) -> Mythos {
        weigh(self.tales_at(place).into_iter())
    }

    /// The tales that have reached `place`, in the order they happened.
    pub fn tales_at(&self, place: PlaceId) -> Vec<&Tale> {
        let ways = self.road_lengths_from(place);
        self.tales
            .iter()
            .filter(|tale| {
                let arrives = tale_arrives(tale, ways[tale.at.index()]);
                arrives.is_some_and(|day| self.date >= day)
            })
            .collect()
    }

    /// The day `tale` reaches `place`. `None` when no road leads there.
    pub fn tale_reaches(&self, tale: &Tale, place: PlaceId) -> Option<Date> {
        tale_arrives(tale, self.road_lengths_from(place)[tale.at.index()])
    }

    /// The towns and temple cities `tale` has reached, first to hear it first.
    pub fn tale_heard_in(&self, tale: &Tale) -> Vec<PlaceId> {
        let ways = self.road_lengths_from(tale.at);
        let mut heard = Vec::new();
        for (index, place) in self.places.iter().enumerate() {
            let arrives = tale_arrives(tale, ways[index]);
            if place.kind != PlaceKind::Landmark && arrives.is_some_and(|day| self.date >= day) {
                let way = ways[index].map(Distance::walk_minutes);
                heard.push((way, PlaceId(index as u32)));
            }
        }
        heard.sort();
        heard.into_iter().map(|(_, id)| id).collect()
    }

    /// Starts a tale at `at`. Nothing happens when one with this key is
    /// already told.
    pub(crate) fn start_tale(
        &mut self,
        key: &str,
        text: &str,
        at: PlaceId,
        tone: Tone,
        size: u32,
    ) -> Option<Event> {
        if self.tales.iter().any(|tale| tale.key == key) {
            return None;
        }
        let size = size.clamp(1, MAX_TALE_SIZE);
        self.tales.push(Tale {
            key: key.to_string(),
            text: text.to_string(),
            at,
            on: self.date,
            tone,
            size,
        });
        Some(Event::TaleStarted {
            text: text.to_string(),
            at,
            tone,
            size,
        })
    }

    /// The player and `id` speak for the first time. A stranger's attitude
    /// moves by what the town they are met in has heard. Someone who has met
    /// the player before, or travelled with them, goes by that instead.
    pub(crate) fn first_meeting(&mut self, id: PersonId) -> Option<Event> {
        let known = self.mythos_at(self.party_at);
        let person = self.people.get_mut(id.index())?;
        if std::mem::replace(&mut person.met, true) || person.in_party || person.dismissed {
            return None;
        }
        let Role::Npc { attitude, .. } = &mut person.sheet.as_mut()?.role else {
            return None;
        };
        let by = known.level * MYTHOS_ATTITUDE;
        let index = match known.tone? {
            Tone::Honoured => (*attitude + by).min(MAX_ATTITUDE),
            Tone::Feared => attitude.saturating_sub(by),
        };
        if index == *attitude {
            return None;
        }
        *attitude = index;
        Some(Event::AttitudeChanged { person: id, index })
    }

    /// The morale a robber the party meets here loses to what they have
    /// heard.
    pub(crate) fn robbers_fear(&self, archetype: Archetype) -> i32 {
        let known = self.mythos_at(self.party_at);
        if archetype == Archetype::Raider && known.tone == Some(Tone::Feared) {
            known.level as i32 * FEARED_MORALE
        } else {
            0
        }
    }

    /// The tales in what just happened: a spirit banished, or its haunt
    /// ended, with somebody there to tell of it.
    pub(crate) fn record_tales(&mut self, events: &[Event]) -> Vec<Event> {
        let mut told = Vec::new();
        for event in events {
            let (Event::SpiritBanished { mob, .. } | Event::HauntEnded { mob, .. }) = event else {
                continue;
            };
            if self.nearby_npcs().is_empty() {
                continue;
            }
            let at = self.party_at;
            let spirit = mob.name().to_lowercase();
            let text = format!("banished a {spirit} near {}", self.place_name(at));
            let key = format!("spirit-{}", mob.as_str());
            told.extend(self.start_tale(&key, &text, at, Tone::Honoured, 1));
        }
        told
    }

    /// The tales of a fight the party won: that they beat bandits, and that
    /// they gave no quarter. A fight needs somebody left to tell of it: a
    /// companion, a foe who lived, or someone standing near.
    pub(crate) fn tales_of_fight(&mut self, foes: &[(PersonId, Archetype)]) -> Vec<Event> {
        let lives = |id: &PersonId| self.person(*id).is_some_and(|person| !person.dead);
        let seen = foes.iter().any(|(id, _)| lives(id)) || !self.nearby_npcs().is_empty();
        if !seen {
            return Vec::new();
        }
        let at = self.party_at;
        let place = self.place_name(at).to_string();
        let bandits = foes.iter().any(|(_, kind)| *kind == Archetype::Raider);
        let killed = foes.iter().any(|(id, _)| !lives(id));
        let mut told = Vec::new();
        if bandits {
            let text = format!("beat bandits near {place}");
            told.extend(self.start_tale("beat-bandits", &text, at, Tone::Honoured, 1));
        }
        if killed {
            let text = format!("gave no quarter near {place}");
            let key = format!("no-quarter-{}", at.index());
            told.extend(self.start_tale(&key, &text, at, Tone::Feared, 1));
        }
        told
    }
}

/// The day a tale has gone `way` from where it happened: at once there, and
/// anywhere else by the end of a day's ride or as many as it takes.
fn tale_arrives(tale: &Tale, way: Option<Distance>) -> Option<Date> {
    let days = way?.walk_minutes().div_ceil(tale_day().walk_minutes());
    Some(tale.on.plus_days(days))
}
