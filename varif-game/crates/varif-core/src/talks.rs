//! Fireside talks (Companions and the Camp, step T9): what companions say of
//! an evening, to the player and to each other.
//!
//! - **The pool.** Each file in `data/camp/` holds one [`Talk`]: who it needs,
//!   what it asks for ([`Condition`], and [`Setting`] for the ground, the
//!   night and what has just happened), and what is said. A talk is written
//!   like any other conversation, except that each [`Node`] can name who
//!   speaks there.
//! - **Two kinds** ([`Manner`]). The player sits with one companion to hear
//!   what is on their mind ([`crate::Command::SitWith`]), or listens at the
//!   fire to a talk between companions or a story
//!   ([`crate::Command::ListenAtFire`]). Either takes the evening
//!   ([`crate::evening`]).
//! - **Which one.** Of those that could be told now, the one that asks for
//!   most ([`Talk::fit`]) is told, and a tie goes by the game's seed and the
//!   day. A pressing one goes before all others. None is told twice.
//!   On the evening after a death there is only the talk about the one who
//!   died ([`crate::mourning`]).
//!
//! A talk is held as a conversation at a node `camp:<talk>/<node>`, so it is
//! saved and answered like any other.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::calendar::MINUTES_PER_DAY;
use crate::command::{CommandError, Event};
use crate::data::{check_tree, unreachable_nodes};
use crate::dialogue::{Compare, Condition, DialogueTree, Entry, Node};
use crate::faction::FactionId;
use crate::ids::PersonId;
use crate::moon::moon_at;
use crate::rng::{derive, DOMAIN_TALKS};
use crate::units::Distance;
use crate::weather::{climates, SkyState};
use crate::world::World;

/// The folder the talks are in, in the data folder.
pub const TALKS_DIR: &str = "camp";
/// What the key of a talk's node begins with in a conversation.
const TALK_NODE: &str = "camp:";

/// How many days something stays fresh enough to talk about. PLACEHOLDER.
pub const LATELY_DAYS: u32 = 3;
/// How near a town a camp is to be near it: half a day on foot. PLACEHOLDER.
pub const NEAR_A_TOWN: Distance = Distance::from_walk_minutes(4 * 60);
/// How far the moon may be from full, in thousandths of its cycle, for the
/// night to count as one of the full moon: two days. PLACEHOLDER.
const FULL_WITHIN: u32 = 50;

/// How the player comes to hear a talk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Manner {
    /// They sit down with the first person of [`Talk::with`].
    Sit,
    /// They listen at the fire.
    Listen,
}

/// The kind of country a camp lies in, by the biome under it. One biome can
/// be more than one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Land {
    Forest,
    Snow,
    HighRock,
    Desert,
    Marsh,
    /// Open grass and tilled fields.
    Open,
}

/// Something that happened to the company, which it may talk about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Happening {
    /// One of the company died.
    Death,
    Robbery,
    /// A spirit began to haunt the player, or came back.
    Haunting,
    QuestEnd,
    /// Somebody joined.
    Joined,
}

/// What a talk can ask of the camp, the night and the last few days
/// ([`Condition::Camp`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Setting {
    Land(Land),
    /// At the foot of a leaguestone.
    Leaguestone,
    /// In the town with this key, or on a road near it ([`NEAR_A_TOWN`]).
    Near(String),
    /// On a road, and this is the next place on it.
    RoadTo(String),
    /// In a camp with its fires lit, and not at a rough halt.
    Pitched,
    /// Under a roof, and not in a camp.
    UnderRoof,
    Sky(SkyState),
    /// Ilys is full, or close to it.
    FullMoon,
    /// A camp with nothing to burn.
    NoFire,
    /// The whole days until some of the company go hungry.
    FoodDays(Compare),
    /// The company has a captive with it.
    Captive,
    /// In the last [`LATELY_DAYS`] days.
    Lately(Happening),
}

/// One fireside talk, as its file in `data/camp/` holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Talk {
    /// The name of its file.
    pub key: String,
    pub manner: Manner,
    /// The companions it needs, by key. All of them must be with the player.
    /// The first speaks wherever a node names nobody.
    pub with: Vec<String>,
    /// What else it asks for, of the first of them.
    #[serde(default)]
    pub when: Condition,
    /// Told before any that is not, whatever fits better.
    #[serde(default)]
    pub pressing: bool,
    /// Can be told more than once, for as long as `when` holds.
    #[serde(default)]
    pub again: bool,
    /// What is said. It opens at the first.
    pub nodes: Vec<Node>,
}

/// Every talk there is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkPool {
    pub talks: Vec<Talk>,
}

/// The talks in `data/camp`, built into the program by `build.rs`: (file
/// stem, text), sorted by stem.
const TALKS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/camp.rs"));

/// The game's talks.
pub fn talk_pool() -> &'static Arc<TalkPool> {
    static POOL: OnceLock<Arc<TalkPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let pool = TalkPool::parse(TALKS).expect("data/camp is checked by the tests");
        Arc::new(pool)
    })
}

impl Land {
    pub const ALL: [Land; 6] = [
        Land::Forest,
        Land::Snow,
        Land::HighRock,
        Land::Desert,
        Land::Marsh,
        Land::Open,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Land::Forest => "Forest",
            Land::Snow => "Snow",
            Land::HighRock => "High rock",
            Land::Desert => "Desert",
            Land::Marsh => "Marsh",
            Land::Open => "Open country",
        }
    }

    /// The biomes of `data/world/maps/biome_table.ron` that are this kind of
    /// country. ASSUMPTION, from their names and colours.
    fn biomes(self) -> &'static [&'static str] {
        match self {
            Land::Forest => &["greenwood", "shentz_ptormia_belt"],
            Land::Snow => &["vin_vonelhyl"],
            Land::HighRock => &["vin_vonelhyl", "shentz_ptormia_belt", "yhlvyn_gorge"],
            Land::Desert => &["koloudian_desert"],
            Land::Marsh => &["marsh"],
            Land::Open => &[
                "shentzlia",
                "upper_shentz",
                "maphlia_piedmont",
                "ptormyk_valley",
                "aphlora_lowlands",
                "yhlgrym_valley",
                "farmland",
            ],
        }
    }
}

impl Happening {
    pub const ALL: [Happening; 5] = [
        Happening::Death,
        Happening::Robbery,
        Happening::Haunting,
        Happening::QuestEnd,
        Happening::Joined,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Happening::Death => "A death",
            Happening::Robbery => "A robbery",
            Happening::Haunting => "A haunting",
            Happening::QuestEnd => "A quest's end",
            Happening::Joined => "Somebody joining",
        }
    }
}

impl Setting {
    pub fn holds(&self, world: &World) -> bool {
        match self {
            Setting::Land(land) => world
                .country()
                .is_some_and(|biome| land.biomes().contains(&biome)),
            Setting::Leaguestone => world.at_leaguestone(),
            Setting::Near(place) => world.is_near(place),
            Setting::RoadTo(place) => {
                let to = world.road_under().map(|journey| journey.to);
                let next = to.and_then(|to| world.place(to));
                next.is_some_and(|next| &next.key == place)
            }
            Setting::Pitched => world.camped && !world.rough_halt,
            Setting::UnderRoof => !world.camped && world.has_evening(),
            Setting::Sky(sky) => world
                .party_weather(climates())
                .is_some_and(|weather| weather.sky == *sky),
            Setting::FullMoon => {
                let moon = moon_at(world.world_time(), world.party_latitude());
                moon.phase_permille.abs_diff(500) <= FULL_WITHIN
            }
            Setting::NoFire => world.camped && !world.can_burn_a_fire(),
            Setting::FoodDays(cmp) => cmp.holds(world.stores().food_days),
            Setting::Captive => !world.captives().is_empty(),
            Setting::Lately(what) => world.lately.get(what).is_some_and(|at| {
                let span = u64::from(LATELY_DAYS) * u64::from(MINUTES_PER_DAY);
                world.absolute_minute() <= at + span
            }),
        }
    }

    /// The key of the place it asks about, if it asks about one.
    pub(crate) fn place(&self) -> Option<&str> {
        match self {
            Setting::Near(place) | Setting::RoadTo(place) => Some(place),
            _ => None,
        }
    }
}

/// How many things `condition`, which holds, asks for.
fn asks_for(condition: &Condition, world: &World, npc: Option<PersonId>) -> usize {
    match condition {
        Condition::Always => 0,
        Condition::All(all) => all.iter().map(|one| asks_for(one, world, npc)).sum(),
        Condition::Any(any) => {
            let held = any.iter().filter(|one| one.holds_for(world, npc));
            held.map(|one| asks_for(one, world, npc))
                .max()
                .unwrap_or_default()
        }
        Condition::About { person, cond } => asks_for(cond, world, world.person_by_key(person)),
        _ => 1,
    }
}

impl Talk {
    fn node(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.key == key)
    }

    /// How closely it fits the evening it could be told on: one for everyone
    /// it needs, and one for each thing it asks for.
    pub fn fit(&self, world: &World) -> usize {
        let first = self.with.first().and_then(|key| world.person_by_key(key));
        self.with.len() + asks_for(&self.when, world, first)
    }

    /// The talk as a conversation of its first speaker's.
    fn tree(&self) -> DialogueTree {
        let opens = self.nodes.first().map(|node| Entry {
            when: Condition::Always,
            node: node.key.clone(),
        });
        // Who speaks is checked apart, as nobody's own tree names anyone.
        let nodes = self.nodes.iter().map(|node| Node {
            by: None,
            ..node.clone()
        });
        DialogueTree {
            entries: opens.into_iter().collect(),
            nodes: nodes.collect(),
        }
    }
}

impl TalkPool {
    /// Reads talks from files: the name of each without `.ron`, and its text.
    pub fn parse<S: AsRef<str>>(files: &[(S, S)]) -> Result<TalkPool, String> {
        let mut talks: Vec<Talk> = Vec::new();
        for (file, text) in files {
            let file = file.as_ref();
            let talk: Talk =
                ron::from_str(text.as_ref()).map_err(|error| format!("{file}.ron: {error}"))?;
            if talk.key != file {
                let key = talk.key;
                return Err(format!(
                    "{file}.ron: it holds the talk \"{key}\"; the file must be named \"{key}.ron\""
                ));
            }
            talks.push(talk);
        }
        Ok(TalkPool { talks })
    }

    pub fn talk(&self, key: &str) -> Option<&Talk> {
        self.talks.iter().find(|talk| talk.key == key)
    }

    /// Everything wrong with the talks, in `world`. The world must have its
    /// quests.
    pub fn problems(&self, world: &World) -> Vec<String> {
        let mut problems = Vec::new();
        let factions: Vec<FactionId> = world.factions.iter().map(|f| f.id.clone()).collect();
        let sites = world.places.iter().flat_map(|place| &place.sites);
        let sites: Vec<String> = sites.map(|site| site.key.clone()).collect();
        let mut keys = BTreeSet::new();
        for talk in &self.talks {
            let key = &talk.key;
            let mut wrong = |what: String| problems.push(format!("the talk \"{key}\" {what}"));
            if !keys.insert(key) {
                wrong("is there twice".to_string());
            }
            if key.contains('/') {
                wrong("has a \"/\" in its key".to_string());
            }
            if talk.with.is_empty() {
                wrong("needs nobody, so nobody can tell it".to_string());
            }
            for (n, person) in talk.with.iter().enumerate() {
                match world.person_by_key(person).and_then(|id| world.person(id)) {
                    None => wrong(format!("needs \"{person}\", who is not there")),
                    Some(person) if person.is_player() => {
                        wrong("needs the player, who is always there".to_string())
                    }
                    Some(_) => {}
                }
                if talk.with[..n].contains(person) {
                    wrong(format!("needs \"{person}\" twice"));
                }
            }
            for node in &talk.nodes {
                let at = &node.key;
                if let Some(by) = node.by.as_ref().filter(|by| !talk.with.contains(by)) {
                    wrong(format!(
                        "has \"{by}\" speak at \"{at}\", but does not need them"
                    ));
                }
                if node.line.trim().is_empty() {
                    wrong(format!("says nothing at \"{at}\""));
                }
                if node.choices.is_empty() {
                    wrong(format!("has no answer at \"{at}\""));
                }
                let next = node.choices.iter().filter_map(|c| c.next.as_deref());
                for next in next.filter(|next| next.contains('/') || *next == crate::quest::BACK) {
                    wrong(format!(
                        "leads from \"{at}\" to \"{next}\", out of the talk"
                    ));
                }
            }
            let tree = talk.tree();
            let checked = check_tree(&tree, &[], &sites, &factions)
                .and_then(|()| crate::data::check_condition(&talk.when, &sites, &factions));
            if let Err(problem) = checked {
                wrong(format!("is not sound: {problem}"));
            }
            for node in unreachable_nodes(&tree) {
                wrong(format!("never comes to \"{node}\""));
            }
            for problem in crate::quest_data::talk_references(world, talk) {
                wrong(format!("is not sound: {problem}"));
            }
        }
        problems
    }
}

impl World {
    /// The talks this world draws on: the game's, unless it was given others.
    pub fn talks(&self) -> &TalkPool {
        self.own_talks.as_ref().unwrap_or_else(|| talk_pool())
    }

    /// Gives this world other talks than the game's, for a test or a try-out.
    /// They are not saved.
    pub fn set_talks(&mut self, talks: TalkPool) {
        self.own_talks = Some(Arc::new(talks));
    }

    /// The biome the party is in. `None` in a town, and where there is no map
    /// of them.
    fn country(&self) -> Option<&str> {
        if self.off_road.is_some() {
            return self.off_road_biome();
        }
        let journey = self.journey?;
        self.journey_biome(journey.from, journey.to)
    }

    /// The road the party is on, or the one it left to stand beside.
    fn road_under(&self) -> Option<crate::world::Journey> {
        self.journey.or(self.off_road.map(|off| off.left))
    }

    fn is_near(&self, place: &str) -> bool {
        let Some(near) = self.find_place(place) else {
            return false;
        };
        match self.road_under() {
            None => self.party_at == near,
            Some(road) => {
                road.from == near && road.walked <= NEAR_A_TOWN
                    || road.to == near && road.left() <= NEAR_A_TOWN
            }
        }
    }

    /// Everyone `talk` needs, while they are all with the player and can be
    /// understood.
    fn tellers(&self, talk: &Talk) -> Option<Vec<PersonId>> {
        let party = self.party_members();
        let there = |key: &String| {
            let id = self.person_by_key(key).filter(|id| party.contains(id))?;
            let talks = self.standing(id).is_some() && self.understanding(id).can_talk();
            talks.then_some(id)
        };
        let tellers: Option<Vec<PersonId>> = talk.with.iter().map(there).collect();
        tellers.filter(|tellers| !tellers.is_empty())
    }

    /// Whether `talk` could be told now.
    pub fn talk_is_ready(&self, talk: &Talk) -> bool {
        (talk.again || !self.talks_told.contains(&talk.key))
            && self
                .tellers(talk)
                .is_some_and(|tellers| talk.when.holds(self, tellers[0]))
    }

    /// The talk the player would hear by sitting down with `person`, or by
    /// listening at the fire.
    fn next_talk(&self, person: Option<PersonId>) -> Option<Cow<'_, Talk>> {
        if let Some((_, talk)) = self.mourning() {
            return person.is_none().then_some(Cow::Owned(talk));
        }
        let manner = person.map_or(Manner::Listen, |_| Manner::Sit);
        let first = person.and_then(|id| self.person(id)).map(|p| &p.key);
        let ready = |talk: &&Talk| {
            talk.manner == manner
                && (first.is_none() || talk.with.first() == first)
                && self.talk_is_ready(talk)
        };
        let ready: Vec<&Talk> = self.talks().talks.iter().filter(ready).collect();
        let rank = |talk: &Talk| (talk.pressing, talk.fit(self));
        let best = ready.iter().map(|talk| rank(talk)).max()?;
        let ready: Vec<&Talk> = ready.into_iter().filter(|t| rank(t) == best).collect();
        // An evening that goes on past midnight is still the same one.
        let day = self
            .absolute_minute()
            .saturating_sub(MINUTES_PER_DAY as u64 / 2)
            / u64::from(MINUTES_PER_DAY);
        let whose = person.map_or(0, |id| u64::from(id.0) + 1);
        let draw = derive(self.game_seed(), DOMAIN_TALKS, &[day, whose]);
        let talk = ready.get((draw % ready.len() as u64) as usize)?;
        Some(Cow::Borrowed(*talk))
    }

    /// The companions with something new to say to the player tonight.
    pub fn who_would_talk(&self) -> Vec<PersonId> {
        let mut party = self.party_members();
        party.retain(|id| Some(*id) != self.player_id() && self.next_talk(Some(*id)).is_some());
        party
    }

    /// Whether there is something to hear at the fire tonight.
    pub fn has_fireside_talk(&self) -> bool {
        self.next_talk(None).is_some()
    }

    /// See [`crate::Command::SitWith`] and [`crate::Command::ListenAtFire`],
    /// for which `person` is `None`.
    pub(crate) fn spend_on_talk(
        &mut self,
        person: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        if !self.has_evening() {
            return Err(CommandError::NoEvening);
        }
        if self.evening_is_spent() {
            return Err(CommandError::EveningSpent);
        }
        if let Some(id) = person.filter(|id| !self.party_members().contains(id)) {
            return Err(CommandError::NotInParty(id));
        }
        let talk = self.next_talk(person).ok_or(CommandError::NothingNew)?;
        let key = talk.key.clone();
        self.spend_evening();
        self.open_talk(&key)
    }

    /// The talk with this key: one of the pool, or one about the dead.
    fn find_talk(&self, key: &str) -> Option<Cow<'_, Talk>> {
        let pooled = self.talks().talk(key).map(Cow::Borrowed);
        pooled.or_else(|| self.mourning_talk(key).map(Cow::Owned))
    }

    /// Opens the talk with this key, whatever it asks for besides those it
    /// needs.
    pub(crate) fn open_talk(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let talk = self.find_talk(key).ok_or(CommandError::NothingNew)?;
        let tellers = self.tellers(&talk).ok_or(CommandError::NothingNew)?;
        let first = talk.nodes.first().ok_or(CommandError::NothingNew)?;
        let at = format!("{TALK_NODE}{key}/{}", first.key);
        let node = self.talk_node(&at).ok_or(CommandError::NothingNew)?;
        let person = self.speaker_of(&node).unwrap_or(tellers[0]);
        let standing = self.standing(person).ok_or(CommandError::NotAnNpc)?;
        self.talks_told.insert(key.to_string());
        self.conversation = Some(person);
        self.conversation_node = Some(at);
        self.conversation_hub = None;
        Ok(vec![Event::ConversationOpened {
            person,
            standing,
            opening: node.line,
        }])
    }

    /// The node of a talk that a conversation is at when at `key`.
    pub(crate) fn talk_node(&self, key: &str) -> Option<Node> {
        let (talk, node) = key.strip_prefix(TALK_NODE)?.split_once('/')?;
        let talk = self.find_talk(talk)?;
        let mut node = talk.node(node)?.clone();
        node.by = node.by.or_else(|| talk.with.first().cloned());
        Some(node)
    }

    /// Whether the conversation under way is a fireside talk.
    pub fn at_fireside(&self) -> bool {
        self.conversation.is_some() && self.current_node_key().starts_with(TALK_NODE)
    }

    /// Who speaks at `node`, if it names someone who is still there to.
    pub(crate) fn speaker_of(&self, node: &Node) -> Option<PersonId> {
        let id = self.person_by_key(node.by.as_ref()?)?;
        self.party_members().contains(&id).then_some(id)
    }

    /// Marks what just happened to the company, for its talks.
    pub(crate) fn note_happenings(&mut self, events: &[Event]) {
        for event in events {
            let ours = |id: &PersonId| self.person(*id).is_some_and(|p| p.is_of_company());
            let what = match event {
                Event::RobbersPaid { .. } => Happening::Robbery,
                Event::Robbed { person, by, .. }
                    if ours(person) && !by.as_ref().is_some_and(ours) =>
                {
                    Happening::Robbery
                }
                Event::HauntStarted { .. } | Event::HauntReemerged { .. } => Happening::Haunting,
                Event::QuestEnded { known: true, .. } => Happening::QuestEnd,
                Event::Recruited { .. } => Happening::Joined,
                _ => continue,
            };
            self.note_happening(what);
        }
    }

    pub(crate) fn note_happening(&mut self, what: Happening) {
        self.lately.insert(what, self.absolute_minute());
    }
}
