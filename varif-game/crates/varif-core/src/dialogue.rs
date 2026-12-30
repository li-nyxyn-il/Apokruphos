//! Scripted dialogue: trees of what an NPC says and what the player may
//! answer, the conditions that gate them, and the actions a choice runs.
//!
//! A [`Condition`] only reads the world. An [`Action`] is stored here as a
//! type; running it belongs to the world's conversation code.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::character::{Akstada, Item, ItemType};
use crate::faction::{FactionId, RoleId};
use crate::favor::Beyond;
use crate::ids::PersonId;
use crate::interpret::Understanding;
use crate::knowledge::Knowledge;
use crate::mythos::Tone;
use crate::npc::{Bucket, DialogueLine};
use crate::quest::Outcome;
use crate::rites::LIFT_HAUNT_SILVER;
use crate::staying::Reason;
use crate::talks::Setting;
use crate::world::World;

/// A whole conversation an NPC can hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueTree {
    /// Tried in order. The first whose condition holds is where the
    /// conversation opens.
    pub entries: Vec<Entry>,
    pub nodes: Vec<Node>,
}

impl DialogueTree {
    /// The node with this key, if the tree has one.
    pub fn node(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.key == key)
    }
}

/// The key of the node a default tree opens at.
pub const DEFAULT_START: &str = "start";

/// The tree an NPC without one of their own talks through, made from flat
/// lines (the world's general lines, then their own).
///
/// It has one entry, always open, into the node [`DEFAULT_START`], whose NPC
/// line is blank. That node offers each line while its bucket is open. A
/// line with a reply leads to a node `reply-<n>` saying it, which offers the
/// same lines again; a line without one leads back to the start. Nothing
/// ends the conversation but leaving it, which is when a farewell is said
/// ([`World::farewell_of`]), so farewells are no part of the tree.
pub fn default_tree(lines: &[DialogueLine]) -> DialogueTree {
    let lines: Vec<&DialogueLine> = lines
        .iter()
        .filter(|line| line.bucket != Bucket::Farewell)
        .collect();
    let reply_key = |index: usize| format!("reply-{}", index + 1);
    let choices: Vec<Choice> = lines
        .iter()
        .enumerate()
        .map(|(index, line)| Choice {
            text: line.text.clone(),
            when: Condition::Bucket(line.bucket),
            actions: Vec::new(),
            next: Some(if line.reply.trim().is_empty() {
                DEFAULT_START.to_string()
            } else {
                reply_key(index)
            }),
        })
        .collect();
    let node = |key: String, line: String| Node {
        key,
        line,
        sprite: None,
        choices: choices.clone(),
        hub: true,
        by: None,
    };
    let mut nodes = vec![node(DEFAULT_START.to_string(), String::new())];
    nodes.extend(
        lines
            .iter()
            .enumerate()
            .filter(|(_, line)| !line.reply.trim().is_empty())
            .map(|(index, line)| node(reply_key(index), line.reply.clone())),
    );
    DialogueTree {
        entries: vec![Entry {
            when: Condition::Always,
            node: DEFAULT_START.to_string(),
        }],
        nodes,
    }
}

/// A way into the tree: a condition and the node it opens at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub when: Condition,
    pub node: String,
}

/// One thing the NPC says, and the answers the player may give.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    /// Unique within the tree.
    pub key: String,
    /// What the NPC says on arriving here.
    pub line: String,
    /// The name of one of the person's sprites to show at this node.
    #[serde(default)]
    pub sprite: Option<String>,
    #[serde(default)]
    pub choices: Vec<Choice>,
    /// Attached topics are offered here, after the node's own choices.
    /// Every node an entry opens at is a hub without saying so.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hub: bool,
    /// The companion who says it, by key, in a fireside talk
    /// ([`crate::talks`]), where more than one may speak. Nowhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A choice that is in no node of the NPC's tree but is attached to the NPC
/// at runtime: by a quest stage, by [`Action::AddTopic`], or, for a topic
/// of the person's own, while a flag is set. Attached topics are offered at
/// hub nodes (see [`Node::hub`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topic {
    /// Unique among the topics beside it.
    pub key: String,
    /// The choice itself. Its `next` may be [`crate::quest::BACK`], which
    /// returns to the hub it was chosen at.
    pub choice: Choice,
    #[serde(default)]
    pub at: TopicPlace,
    /// Detached once said (or, for an opening, once opened).
    #[serde(default, skip_serializing_if = "is_false")]
    pub once: bool,
    /// For a person's own topic: attached exactly while this flag is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub while_flag: Option<String>,
}

/// Where an attached topic shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TopicPlace {
    /// At every hub node.
    #[default]
    Hubs,
    /// Only at this node of the NPC's tree, if it is a hub.
    Node(String),
    /// The conversation opens at the topic's `next` node, ahead of the
    /// tree's entries. The choice's text is not shown and its actions run
    /// as the conversation opens.
    Opening,
}

/// One answer the player may give.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// What the player says.
    pub text: String,
    /// The choice is offered only while this holds.
    #[serde(default)]
    pub when: Condition,
    #[serde(default)]
    pub actions: Vec<Action>,
    /// The node this leads to. `None` ends the conversation.
    #[serde(default)]
    pub next: Option<String>,
}

/// A test of a number against a bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Compare {
    AtLeast(u32),
    AtMost(u32),
    /// Both ends are included.
    Between(u32, u32),
}

impl Compare {
    /// True when `value` passes the test.
    pub fn holds(self, value: u32) -> bool {
        match self {
            Compare::AtLeast(low) => value >= low,
            Compare::AtMost(high) => value <= high,
            Compare::Between(low, high) => (low..=high).contains(&value),
        }
    }
}

/// A question about the world that is either true or false. It never
/// changes the world.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Condition {
    #[default]
    Always,
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Not(Box<Condition>),
    /// This NPC's attitude toward the player.
    Attitude(Compare),
    /// Their primary faction's hostility index toward the player.
    Hostility(Compare),
    Friendliness(Compare),
    /// One of the buckets open to the NPC.
    Bucket(Bucket),
    FactionHostility {
        from: FactionId,
        toward: FactionId,
        cmp: Compare,
    },
    /// The NPC is the head of this faction.
    IsFactionHead(FactionId),
    /// The NPC holds this role in the faction, counting the default role
    /// for a member who holds none.
    HasRole {
        faction: FactionId,
        role: RoleId,
    },
    /// The NPC belongs to the faction or to one below it.
    IsWithin(FactionId),
    /// The faction is in play.
    FactionActive(FactionId),
    /// How many of the player's crimes the faction, or any faction below
    /// it, holds open.
    OpenCrimes {
        faction: FactionId,
        cmp: Compare,
    },
    IsFollower,
    InParty,
    Recruitable,
    /// The NPC is a follower the party dismissed and has not recruited
    /// again, so a tree can offer them a way back.
    Dismissed,
    /// The player's pack holds at least `count` of the named item.
    PlayerHas {
        item: String,
        count: u32,
    },
    /// The NPC's pack holds at least `count` of the named item.
    NpcHas {
        item: String,
        count: u32,
    },
    /// The party's coins together are worth at least this much copper.
    CanPay {
        copper: u32,
    },
    /// The Akstada is one of the four in tonight's sky.
    AkstadaUp(Akstada),
    /// The level the player and the NPC understand each other at, from 0 to 7
    /// ([`World::understanding`]). Lines for the learned ask for 5 or more.
    Tongue(Compare),
    /// Someone in the party interprets for the player and the NPC, and so
    /// hears what is said: this person, by key, or anyone at all.
    Interpreted {
        by: Option<String>,
    },
    /// The Mythos Level the player is known at where the party is, from 0 to
    /// 5 ([`World::mythos_at`]).
    Mythos(Compare),
    /// The player is known here more for tales of this kind.
    KnownFor(Tone),
    /// The tale with this key has reached the place the party is at.
    HeardTale(String),
    /// The player stands at least this well with a Beyond, from -1 (Forsaken)
    /// to 3 (Chosen). `at_least: 0` asks that they are not forsaken.
    Favor {
        beyond: Beyond,
        at_least: i32,
    },
    /// The player holds a text, by its key in `data/texts.ron`.
    HoldsText(String),
    /// This fireside talk has been told, or begun ([`crate::talks`]).
    TalkTold(String),
    /// The player adheres to the Apokruphal teaching of a Beyond.
    Adheres(Beyond),
    /// A flag is set in the world.
    Flag(String),
    /// The world clock is in the hours, ends included. Wraps past midnight
    /// when `from` is after `to`.
    HourBetween {
        from: u32,
        to: u32,
    },
    /// The party stands at the site with this key.
    PartyAtSite(String),
    /// The player knows the crossing, or has explored every cell of the
    /// area ([`crate::knowledge`]).
    Knows(Knowledge),
    /// The quest is at the stage now (and not over).
    QuestAt {
        quest: String,
        stage: String,
    },
    /// The quest has started and is not over.
    QuestRunning(String),
    /// The quest is over, with this outcome when one is given.
    QuestEnded {
        quest: String,
        outcome: Option<Outcome>,
    },
    /// The quest has been at the stage, at any time.
    QuestVisited {
        quest: String,
        stage: String,
    },
    /// The objective of the quest's current stage is done.
    ObjectiveDone {
        quest: String,
        objective: String,
    },
    /// The NPC has this topic attached (`quest/key`, or a key of their own).
    HasTopic(String),
    /// The player is within the faction.
    PlayerInFaction(FactionId),
    /// The person, by key, is dead.
    PersonDead(String),
    /// Asks the condition about another person, by key, in place of the
    /// NPC being talked to. Lets a quest ask about anyone.
    About {
        person: String,
        cond: Box<Condition>,
    },
    /// Asks about the camp, the night or the last few days. Made for
    /// fireside talks ([`crate::talks`]), and true or false anywhere.
    Camp(Setting),
}

/// What a chosen answer does to the world.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Moves the NPC's attitude, keeping it from 0 to 100.
    ChangeAttitude(i32),
    SetAttitude(u32),
    ChangeHostility {
        from: FactionId,
        toward: FactionId,
        by: i32,
    },
    /// The NPC's pack to the player's.
    GiveItem {
        item: String,
        count: u32,
    },
    /// The player's pack to the NPC's.
    TakeItem {
        item: String,
        count: u32,
    },
    /// The party pays the NPC this much copper, in any coins, and gets
    /// change. The coins leave the game: the NPC does not carry them.
    Pay {
        copper: u32,
    },
    /// The party pays back what the player owes the NPC for a ransom
    /// ([`crate::captivity`]), or owes a faction they belong to.
    RepayDebt,
    /// The player gives themselves up to the NPC, a guard or a magistrate,
    /// for every open crime the town answers for ([`crate::law`]): half the
    /// days, or half the price.
    AnswerToLaw {
        pay: bool,
    },
    /// The party gives one of its captives, by key, to the NPC
    /// ([`crate::captives`]): for a ransom, or to the law.
    GiveUpCaptive {
        captive: String,
        ransom: bool,
    },
    /// The party sells one of its captives, by key, to the NPC, a slaver
    /// ([`crate::slaver`]).
    SellCaptive {
        captive: String,
    },
    /// The party buys back someone it sold to the NPC, by key.
    BuyBack {
        person: String,
    },
    /// Made from nothing and given to the player.
    GrantItem(Item),
    /// Takes the NPC into the party, whether or not they are recruitable.
    Recruit,
    /// Sends a follower away: they leave the party, are marked dismissed,
    /// and get back what joining set aside. Fails for anyone not following.
    Dismiss,
    /// What a companion (by key; `None` for the NPC being talked to) follows
    /// the player for from now on ([`crate::staying`]).
    SetReason {
        person: Option<String>,
        reason: Reason,
    },
    /// The companion goes out to scout, forage or hunt near the party and
    /// comes back ([`crate::errands`]). Fails in a town.
    SendOut(crate::errands::Task),
    /// A companion goes on alone, on a road that leaves the map, and is not
    /// seen again. Fails in a fight, while the party is held and far from any
    /// road, so a quest waits until they can.
    GoOnAlone {
        person: Option<String>,
    },
    /// A companion leaves the party for home, as [`Action::Dismiss`] sends
    /// one, and can be asked along again. Fails when [`Action::GoOnAlone`]
    /// does.
    GoHome {
        person: Option<String>,
    },
    /// Tells the player of a crossing or an area of the map, or marks a
    /// point on it. The event names this NPC as the source.
    Reveal(Knowledge),
    /// Takes the mark with this key off the player's map. Nothing happens if
    /// the player took it off first.
    Unmark(String),
    SetRecruitable(bool),
    SetFlag(String),
    ClearFlag(String),
    WriteJournal(String),
    /// Ends the conversation in a fight. COMBAT: placeholder until combat exists.
    StartCombat,
    /// Gives the NPC a role in the faction.
    AssignRole {
        faction: FactionId,
        role: RoleId,
    },
    /// Takes a role in the faction from the NPC.
    RemoveRole {
        faction: FactionId,
        role: RoleId,
    },
    /// Records a crime of this kind by the player against the NPC, where the
    /// party is.
    RecordCrime {
        kind: String,
    },
    /// Pardons every open crime of the player's held by the faction or any
    /// faction below it.
    PardonCrimes(FactionId),
    /// Starts the quest at its first stage.
    StartQuest(String),
    /// Moves the quest to the stage at once, whatever its exits say.
    SetQuestStage {
        quest: String,
        stage: String,
    },
    /// Makes an unseen quest known.
    RevealQuest(String),
    /// Ends the quest as failed.
    FailQuest(String),
    /// Fires the quest's [`crate::Trigger::Signal`] with this name.
    Signal {
        quest: String,
        name: String,
    },
    /// Attaches a topic to a person (by key; `None` for the NPC being
    /// talked to). The topic is `quest/key` or a key of their own.
    AddTopic {
        person: Option<String>,
        topic: String,
    },
    /// Detaches a topic from a person, as [`Action::AddTopic`] names them.
    RemoveTopic {
        person: Option<String>,
        topic: String,
    },
    /// The player joins the faction, with the role when one is given.
    JoinFaction {
        faction: FactionId,
        role: Option<RoleId>,
    },
    /// The player leaves the faction.
    LeaveFaction(FactionId),
    /// The NPC teaches the player the litany, and the names it speaks
    /// ([`crate::rites`]). Offered only by an NPC who knows it.
    TeachLitany,
    /// The NPC, a merchant, shows the player what they have
    /// ([`crate::World::trade_view`]), or says why they are not trading.
    ShowWares,
    /// The NPC, a Kraiark who knows the litany, spends an evening lifting
    /// the player's oldest haunt. It always works, and hearing it teaches
    /// the player the litany. Offered only while something haunts the player.
    LiftHaunt,
    /// The party takes places in the caravan that leaves today from where
    /// it is for the place with this key, for the fare or as its guards
    /// ([`crate::caravan`]).
    JoinCaravan {
        to: String,
        guard: bool,
    },
    /// The clock moves on to the next time it reads this hour, 0 to 23: a
    /// whole day when it reads it now. End the conversation with the same
    /// choice, since the night may bring anything.
    WaitUntil {
        hour: u32,
    },
    /// Leaves an open wound on the player.
    WoundPlayer(crate::combat::Severity),
    /// Starts a tale of something the player did ([`crate::mythos`]), at a
    /// place by key, or where the party is. Told once, by its key.
    StartTale {
        key: String,
        /// What the player did, to follow "You".
        text: String,
        #[serde(default)]
        at: Option<String>,
        tone: Tone,
        /// From 1 to 3.
        size: u32,
    },
    /// The player does something that whoever sees it may care about
    /// ([`crate::cares`]). One done to a companion is done to the NPC.
    Show(crate::cares::Act),
    /// The player does something that offends a Beyond, by its key in
    /// `data/beyonds.ron` ([`crate::favor`]). The choice it is on asks the
    /// player again, with a warning, before anything on it is done.
    GraveAct(String),
    /// The player understands a Divine Insight, by its key in
    /// `data/beyonds.ron`.
    Insight(String),
    /// The player finds a text, by its key in `data/texts.ron`
    /// ([`crate::library`]).
    FindText(String),
    /// The player has done the task that level 7 of a tongue asks for.
    ScholarTask(crate::character::Tongue),
    /// The player finds the Apokruphal teaching of a Beyond, and may adhere
    /// to it from then on ([`crate::apokrupha`]).
    FindTeaching(Beyond),
}

/// What a merchant is asked to open a trade, offered at every hub after the
/// topics.
pub(crate) fn trade_choice() -> Choice {
    Choice {
        text: "Show me what you have.".to_string(),
        when: Condition::Always,
        actions: vec![Action::ShowWares],
        next: Some(crate::quest::BACK.to_string()),
    }
}

/// What the player says to ask someone along, with whoever will think less of
/// the player for it. PLACEHOLDER words.
pub(crate) fn join_choice(shunned_by: &[String]) -> Choice {
    let price = match shunned_by {
        [] => String::new(),
        names => format!(" (The {} will think less of you.)", names.join(" and the ")),
    };
    Choice {
        text: format!("Travel with me.{price}"),
        when: Condition::Always,
        actions: vec![Action::Recruit],
        next: Some(crate::quest::BACK.to_string()),
    }
}

/// What such a Kraiark is asked, for a silver. The conversation ends, as the
/// evening passes. ASSUMPTION: the player's words are invented.
pub(crate) fn lift_haunt_choice(spirit: &str) -> Choice {
    let copper = ItemType::Silver
        .coin_value()
        .unwrap_or_default()
        .saturating_mul(LIFT_HAUNT_SILVER);
    Choice {
        text: format!(
            "Will you lift the {spirit} that haunts me? ({LIFT_HAUNT_SILVER} silver, an evening)"
        ),
        when: Condition::Always,
        actions: vec![Action::Pay { copper }, Action::LiftHaunt],
        next: None,
    }
}

/// What the player says to pay back `copper` they owe, offered at every hub
/// while they owe it and have it. PLACEHOLDER words.
pub(crate) fn repay_choice(copper: u32) -> Choice {
    Choice {
        text: format!(
            "Here is what I owe you: {}.",
            crate::text::coins_text(copper)
        ),
        when: Condition::Always,
        actions: vec![Action::RepayDebt],
        next: Some(crate::quest::BACK.to_string()),
    }
}

/// What the player says to hand a captive to the law, or to have a ransom for
/// them, offered at every hub of someone who would take them. PLACEHOLDER
/// words.
pub(crate) fn captive_choice(key: &str, name: &str, ransom: Option<u32>) -> Choice {
    Choice {
        text: match ransom {
            Some(copper) => format!(
                "{name} is yours again for {}.",
                crate::text::coins_text(copper)
            ),
            None => format!("I have brought you {name}. Judge them."),
        },
        when: Condition::Always,
        actions: vec![Action::GiveUpCaptive {
            captive: key.to_string(),
            ransom: ransom.is_some(),
        }],
        next: Some(crate::quest::BACK.to_string()),
    }
}

/// What the player says to sell a captive, offered at every hub of a slaver.
/// The player is asked again first. PLACEHOLDER words.
pub(crate) fn sale_choice(key: &str, name: &str, copper: u32) -> Choice {
    let coins = crate::text::coins_text(copper);
    Choice {
        text: format!("Take {name}. I will have {coins} for them."),
        when: Condition::Always,
        actions: vec![
            Action::GraveAct(crate::slaver::KEEP_IN_BONDAGE.to_string()),
            Action::SellCaptive {
                captive: key.to_string(),
            },
        ],
        next: Some(crate::quest::BACK.to_string()),
    }
}

/// What the player says to have back someone they sold. PLACEHOLDER words.
pub(crate) fn buy_back_choice(key: &str, name: &str, copper: u32) -> Choice {
    let coins = crate::text::coins_text(copper);
    Choice {
        text: format!("I want {name} back, and free. ({coins})"),
        when: Condition::Always,
        actions: vec![Action::BuyBack {
            person: key.to_string(),
        }],
        next: Some(crate::quest::BACK.to_string()),
    }
}

/// What the player says to give themselves up, offered at every hub of a
/// guard or a magistrate while the town has something against them. The talk
/// ends with a cell, and goes on after a payment. PLACEHOLDER words.
pub(crate) fn surrender_choice(sentence: &crate::law::Sentence, pay: bool) -> Option<Choice> {
    let text = match (pay, sentence.days) {
        (true, _) => format!(
            "I will pay for what I did here. ({})",
            crate::text::coins_text(sentence.copper?)
        ),
        (false, 1) => "I give myself up. (1 day in a cell)".to_string(),
        (false, days) => format!("I give myself up. ({days} days in a cell)"),
    };
    Some(Choice {
        text,
        when: Condition::Always,
        actions: vec![Action::AnswerToLaw { pay }],
        next: pay.then(|| crate::quest::BACK.to_string()),
    })
}

/// What a Kraiark who would teach the litany is asked, offered at every hub
/// after the topics. ASSUMPTION: the player's words are invented.
pub(crate) fn litany_choice() -> Choice {
    Choice {
        text: "Will you teach me the litany?".to_string(),
        when: Condition::Always,
        actions: vec![Action::TeachLitany],
        next: Some(crate::quest::BACK.to_string()),
    }
}

/// A picture an NPC can be shown with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sprite {
    /// "portrait", "hostile" and so on. Unique per person.
    pub name: String,
    /// Relative to the game's assets folder.
    pub path: String,
    /// Set when the image is a sheet of frames.
    #[serde(default)]
    pub frame: Option<Frame>,
}

/// Which frame of a sheet to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub columns: u32,
    pub rows: u32,
    pub index: u32,
}

/// How many of the named item a pack holds, by stack name.
fn held(pack: &[Item], name: &str) -> u32 {
    pack.iter()
        .filter(|item| item.name == name)
        .fold(0u32, |sum, item| sum.saturating_add(item.count))
}

impl Condition {
    /// Adds the people, by key, this cannot hold without. One of several
    /// ways ([`Condition::Any`]) and what must not hold name nobody.
    pub(crate) fn names<'a>(&'a self, out: &mut BTreeSet<&'a str>) {
        match self {
            Condition::All(inner) => inner.iter().for_each(|c| c.names(out)),
            Condition::About { person, cond } if !matches!(**cond, Condition::Not(_)) => {
                out.insert(person);
            }
            Condition::Interpreted { by: Some(person) } => {
                out.insert(person);
            }
            _ => {}
        }
    }

    /// Whether this holds for the NPC `npc` in `world`.
    pub fn holds(&self, world: &World, npc: PersonId) -> bool {
        self.holds_for(world, Some(npc))
    }

    /// Whether this holds in `world`, for the NPC `npc` when there is one.
    /// With none (a quest's guard), a question about the NPC is false; use
    /// [`Condition::About`] to ask about someone by name.
    pub fn holds_for(&self, world: &World, npc: Option<PersonId>) -> bool {
        let standing = npc.and_then(|npc| world.standing(npc));
        let person = npc.and_then(|npc| world.person(npc));
        match self {
            Condition::Always => true,
            Condition::All(all) => all.iter().all(|c| c.holds_for(world, npc)),
            Condition::Any(any) => any.iter().any(|c| c.holds_for(world, npc)),
            Condition::Not(inner) => !inner.holds_for(world, npc),
            Condition::Attitude(cmp) => standing.is_some_and(|s| cmp.holds(s.attitude)),
            Condition::Hostility(cmp) => standing.is_some_and(|s| cmp.holds(s.hostility)),
            Condition::Friendliness(cmp) => standing.is_some_and(|s| cmp.holds(s.friendliness)),
            Condition::Bucket(bucket) => standing.is_some_and(|s| s.buckets().contains(bucket)),
            Condition::FactionHostility { from, toward, cmp } => {
                cmp.holds(world.hostility_toward(from, toward))
            }
            Condition::IsFactionHead(faction) => npc.is_some() && world.head_of(faction) == npc,
            Condition::HasRole { faction, role } => {
                npc.is_some_and(|npc| world.has_role(npc, faction, role))
            }
            Condition::IsWithin(faction) => npc.is_some_and(|npc| world.is_within(npc, faction)),
            Condition::FactionActive(faction) => world.is_active(faction),
            Condition::OpenCrimes { faction, cmp } => world
                .player_id()
                .is_some_and(|player| cmp.holds(world.open_crimes_within(faction, player))),
            Condition::IsFollower => person.is_some_and(|p| p.is_follower()),
            Condition::InParty => person.is_some_and(|p| p.in_party),
            Condition::Recruitable => person.is_some_and(|p| p.recruitable),
            Condition::Dismissed => person.is_some_and(|p| p.dismissed),
            Condition::PlayerHas { item, count } => world
                .people
                .iter()
                .find(|p| p.is_player())
                .and_then(|p| p.sheet.as_ref())
                .is_some_and(|sheet| held(&sheet.inventory, item) >= *count),
            Condition::NpcHas { item, count } => person
                .and_then(|p| p.sheet.as_ref())
                .is_some_and(|sheet| held(&sheet.inventory, item) >= *count),
            Condition::CanPay { copper } => world.party_purse() >= *copper,
            Condition::AkstadaUp(akstada) => world.sky.majors().contains(akstada),
            Condition::Tongue(cmp) => {
                npc.is_some_and(|npc| cmp.holds(world.understanding(npc).level()))
            }
            Condition::Interpreted { by } => npc.is_some_and(|npc| {
                let Understanding::Through { interpreter, .. } = world.understanding(npc) else {
                    return false;
                };
                by.as_ref()
                    .is_none_or(|key| world.person_by_key(key) == Some(interpreter))
            }),
            Condition::Mythos(cmp) => cmp.holds(world.mythos_at(world.party_at).level),
            Condition::KnownFor(tone) => world.mythos_at(world.party_at).tone == Some(*tone),
            Condition::HeardTale(key) => {
                let heard = world.tales_at(world.party_at);
                heard.iter().any(|tale| &tale.key == key)
            }
            Condition::HoldsText(key) => world.library.held.contains(key),
            Condition::TalkTold(key) => world.talks_told.contains(key),
            Condition::Adheres(beyond) => world.favor.adheres(*beyond),
            Condition::Favor { beyond, at_least } => world.favor.standing(*beyond) >= *at_least,
            Condition::Flag(flag) => world.flags.contains(flag),
            Condition::HourBetween { from, to } => {
                if from <= to {
                    (*from..=*to).contains(&world.hour)
                } else {
                    world.hour >= *from || world.hour <= *to
                }
            }
            Condition::PartyAtSite(key) => world
                .party_site
                .zip(world.place(world.party_at))
                .and_then(|(site, place)| place.site(site))
                .is_some_and(|site| &site.key == key),
            Condition::Knows(knowledge) => world.known.knows(knowledge),
            Condition::QuestAt { quest, stage } => world
                .quest_state(quest)
                .is_some_and(|s| !s.is_over() && &s.stage == stage),
            Condition::QuestRunning(quest) => world.quest_running(quest),
            Condition::QuestEnded { quest, outcome } => {
                world.quest_state(quest).is_some_and(|s| match outcome {
                    Some(outcome) => s.outcome.as_ref() == Some(outcome),
                    None => s.is_over(),
                })
            }
            Condition::QuestVisited { quest, stage } => {
                world.quest_state(quest).is_some_and(|s| s.visited(stage))
            }
            Condition::ObjectiveDone { quest, objective } => world
                .quest_state(quest)
                .is_some_and(|s| s.objectives.contains(objective)),
            Condition::HasTopic(topic) => {
                npc.is_some_and(|npc| world.topics_of(npc).iter().any(|(id, _)| id == topic))
            }
            Condition::PlayerInFaction(faction) => world
                .player_id()
                .is_some_and(|player| world.is_within(player, faction)),
            Condition::PersonDead(key) => world
                .person_by_key(key)
                .and_then(|id| world.person(id))
                .is_some_and(|p| p.dead),
            Condition::About { person, cond } => world
                .person_by_key(person)
                .is_some_and(|id| cond.holds_for(world, Some(id))),
            Condition::Camp(setting) => setting.holds(world),
        }
    }
}
