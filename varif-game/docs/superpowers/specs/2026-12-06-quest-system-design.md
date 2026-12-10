# Quests, triggers and dynamic dialogue: design

[[apokruphos-documents-hub]]

Date: 2026-12-06. Status: every open question answered (see "Decided");
awaiting the author's approval to build. No code changes until then.

## Intent

The game has no quests yet. What it has is the raw material a quest system
needs: world flags (`World::flags`), a journal, dialogue trees with conditions
and actions (`dialogue.rs`), factions with roles, membership and a crime
ledger (PR #65), a calendar, places with sites, and a single deterministic
entry point for change (`World::apply` and `World::advance`, replayed by
`replay.rs`).

The author wants:

- **Quests that branch on the player's choices.** A quest is a set of
  **stages**; which stage comes next depends on what the player does.
- **A quest type**: faction quest, follower quest, region quest, and so on.
- **Many ways to advance a quest**: dialogue, entering a place, killing or
  attacking certain NPCs, acquiring items, reaching a date or letting time
  pass, joining a faction, forming a faction, and more.
- **Dialogue options that flags can add to or remove from an NPC.** Today a
  new line of conversation means a new entry and a new start node, guarded by
  a growing tangle of flag conditions (Maikah's tree already has four entries
  for `met`, `rejected-recruit` and `pissed-off`). Quest paths should be able
  to appear on an NPC and vanish again without touching the NPC's own tree.
- **Editor tooling** to create and edit quests.

Thematically this should serve sociological storytelling: quests that move on
without the player watching (a deadline passes, a faction acts), outcomes
that are recorded rather than judged, and branches that close for good once
the player has chosen.

## Goals

1. A quest file format, one file per quest under `data/quests/`, loaded with
   the world, checked by the loader, edited in the editor.
2. Quests are **state machines**: stages joined by **transitions**. Each
   transition has a **trigger** (what must happen), an optional **guard**
   (a `Condition` that must hold), the **actions** it runs, and the stage it
   leads to. Branching is simply a stage with more than one way out; the
   first that fires wins and the others close.
3. One **trigger vocabulary** covering every kind the author listed, built on
   the `Event`s the world already raises, plus the few new events and
   commands that are missing (joining and forming factions, killing and
   attacking).
4. **Dialogue topics**: choices that can be attached to and detached from an
   NPC at runtime, by a flag, a dialogue action, or a quest stage, and that
   show at the NPC's opening node without a new entry.
5. **Quests can own their dialogue.** A quest's conversation nodes live in the
   quest file, so a quest is one self-contained thing to write, read and test.
6. A **Quests mode** in the editor: list, stage editor, a graph view of the
   branches, the quest's dialogue, checks, and a test bench.
7. Everything stays deterministic and replayable: quest progress happens
   only inside `apply` and `advance`.

## Non-goals (for this pass)

- Combat. Killing and attacking get events and a placeholder command so
  quests can use them now; combat will raise the same events later.
- Quest rewards beyond what actions already do (items, attitude, hostility,
  flags, roles, pardons). No experience or money system is added here.
- Procedurally generated quests (radiant errands). The format should not
  rule them out, but none are generated.
- A player-facing quest log screen beyond what the GUI needs to show the
  active quests and their current stage text. A styled log comes later.
- An item registry. Items stay matched by name, as `PlayerHas` does today.

## Anti-goals

- Quest logic hidden in NPC files. A writer should never have to open five
  people files to understand one quest.
- Triggers that depend on frame timing or the host. A quest must advance the
  same way on replay.
- A second condition language. Quests reuse `Condition` and `Action`.
- Stages that silently dead-end: the editor must flag a non-final stage with
  no way out.

## Constraints (from the existing code)

- `Condition::holds(world, npc)` always has an NPC. Quest guards have none, so
  NPC-relative conditions need a defined meaning without one (see "Conditions
  without an NPC").
- Items are `Item { name, count, .. }` in a person's `sheet.inventory`; there is
  no item id.
- `Choice.next` is `Option<String>`: a node key or the end.
- The player's factions are `Character::primary` (`player`) and
  `Character::secondary`. There is no command to join a faction and nothing to
  form one; `Faction::joinable` exists but nothing reads it for the player.
- People have no dead state.
- The world is saved whole with `to_ron`, so anything added to `World` must
  serialize, and old saves must load (`#[serde(default)]`).

## The model

### Quest (definition, from data)

```rust
pub struct QuestDef {
    pub key: QuestId,                 // "the-klate-ledger"
    pub name: String,                 // "The Klate Ledger"
    pub kind: QuestKind,
    /// One or two sentences for the editor and the log.
    pub summary: String,
    #[serde(default)]
    pub notes: String,                // editor only
    /// How the quest begins. See "Starting a quest".
    pub start: Start,
    /// The stage the quest is at when it starts.
    pub first: StageId,
    pub stages: Vec<Stage>,
    /// Conversation nodes this quest adds to NPCs. See "Dialogue topics".
    #[serde(default)]
    pub dialogue: Vec<QuestNode>,
    /// Runs unseen until revealed by an action or a stage (`reveal: true`).
    #[serde(default)]
    pub hidden: bool,
}

pub enum QuestKind {
    Main,
    Faction(FactionId),   // offered by or about a faction
    Follower(String),     // person key of the follower
    Region(RegionId),
    Side,
}
```

The kind groups quests in the log and the editor, and it **changes how the
quest behaves** (decided). The kind rules below are on by default; a quest can
turn them off with `rules: (pause: false, fail: false, members_only: false,
only_in_region: false)`. `pause` and `fail` switch the kind's pausing and
failing off as a whole; `members_only` and `only_in_region` switch the two
optional rules on.

| Kind | Rule |
|---|---|
| Main | Cannot be abandoned. Never hidden once started. |
| Faction | **Paused** (no exits tested, no clocks run) while the faction is inactive. **Fails** if the player leaves the faction, when the quest requires membership (`members_only: true`). |
| Follower | **Paused** while the follower is out of the party (dismissed). **Fails** if the follower dies. |
| Region | Paused while the party is outside the region, when `only_in_region: true` (off by default: most region quests should keep moving while the player is away). |
| Side | Can be abandoned by the player (`Command::AbandonQuest`), ending it with `Outcome::Abandoned`. |

A paused quest's `StageAge` and `QuestAge` clocks stop. `Date` triggers do
not: a date is a date. A rule that fails a quest ends it at once with
`Outcome::Failed` and an event naming the rule, so dialogue can tell "failed
because Maikah died" from an authored failure.

### Stage

```rust
pub struct Stage {
    pub key: StageId,                 // "find-the-ledger"
    /// The journal line written when the stage is entered. Blank writes none.
    pub journal: String,
    /// Short text for the log's "current objective".
    pub objective: String,
    /// Run once on entering the stage.
    #[serde(default)]
    pub on_enter: Vec<Action>,
    /// Topics attached while the quest is at this stage, removed on leaving.
    #[serde(default)]
    pub topics: Vec<TopicRef>,
    /// Things to do here in any order (see below).
    #[serde(default)]
    pub objectives: Vec<Objective>,
    /// Entering this stage makes an unseen quest known.
    #[serde(default)]
    pub reveal: bool,
    /// The ways out, tried in order. Empty only for an ending.
    #[serde(default)]
    pub exits: Vec<Transition>,
    /// Set on an ending: the quest is over when it gets here.
    #[serde(default)]
    pub ending: Option<Outcome>,
}

pub enum Outcome { Succeeded, Failed, Abandoned, Other(String) }
```

`Outcome::Other` lets the author name endings that are neither success nor
failure ("sided with the Prefect", "burned the ledger"). Later quests and
dialogue test them with `Condition::QuestEnded`.

### Transition

```rust
pub struct Transition {
    pub trigger: Trigger,
    /// Must also hold when the trigger fires.
    #[serde(default)]
    pub when: Condition,
    #[serde(default)]
    pub actions: Vec<Action>,
    pub to: StageId,
}
```

**Branching** is a stage with several exits. Example: at `find-the-ledger`,
"give the ledger to the Prefect" leads to `prefect-has-it`, "burn it" leads to
`ledger-burned`, and "thirty days pass" leads to `too-late` (an ending,
Failed). Whichever fires first decides; the others are gone because the quest
has left the stage. Branches can merge again by pointing at the same stage.

**Several things in any order** ("speak to the magistrate *and* find the
ledger") has its own form (decided): a stage may list **objectives**.

```rust
pub struct Objective {
    pub key: String,          // "see-magistrate"
    pub text: String,         // shown in the log, ticked when done
    pub trigger: Trigger,
    #[serde(default)]
    pub when: Condition,
    #[serde(default)]
    pub actions: Vec<Action>, // run when it is done
    /// Not needed for ObjectivesDone (a bonus the player may skip).
    #[serde(default)]
    pub optional: bool,
    /// Hidden in the log until done.
    #[serde(default)]
    pub hidden: bool,
}
```

`Stage` gains `objectives: Vec<Objective>`. Each is tested like an exit, but
completing one only marks it done (kept in the quest's state) and runs its
actions; it does not leave the stage. The trigger `ObjectivesDone` fires
once every objective that is not optional is done, and
`Condition::ObjectiveDone { quest, objective }` lets an exit or a dialogue
choice care about an optional one ("you also found the second key?").
Objectives are checked before exits in each round, so an objective and the
exit it completes can land on the same command.

### Trigger

Two families: **event triggers** fire on something that happened during the
`apply` or `advance` just run; **state triggers** fire whenever a check after
it finds the world in a given state. State triggers are what make "the player
has 3 iron keys" work no matter how the keys arrived.

```rust
pub enum Trigger {
    // ---- dialogue
    /// A choice that runs `Action::Signal(quest, name)` was said.
    Signal(String),
    /// The conversation reached this node of this person's tree, or of this
    /// quest's dialogue.
    ReachedNode { person: String, node: String },
    /// A conversation with this person ended (after any node).
    TalkedTo(String),

    // ---- places
    EnteredPlace(PlaceKey),
    EnteredSite { place: PlaceKey, site: String },
    EnteredRegion(RegionId),
    /// The party is at this place (state: also true if already there).
    AtPlace(PlaceKey),

    // ---- people
    Killed { who: Who, count: u32 },
    Attacked { who: Who, count: u32 },
    Recruited(String),
    Dismissed(String),

    // ---- items
    /// The player holds at least this many (state).
    Has { item: String, count: u32 },
    /// The player was given, granted or took at least one (event).
    Acquired(String),
    /// The player gave this to an NPC (event, via TakeItem).
    HandedOver { item: String, to: Option<String> },

    // ---- time
    /// The world clock is at or past this date and hour (state).
    Date { date: Date, hour: u32 },
    /// This long since the quest entered the current stage (state).
    StageAge { days: u32, hours: u32 },
    /// This long since the quest started (state).
    QuestAge { days: u32, hours: u32 },

    // ---- factions
    JoinedFaction(FactionId),
    LeftFaction(FactionId),
    /// The player formed a faction (of this kind, when given).
    FormedFaction(Option<FactionKind>),
    GainedRole { faction: FactionId, role: RoleId },
    CrimeRecorded { kind: Option<String>, by: Option<FactionId> },
    Pardoned(FactionId),

    // ---- the story
    FlagSet(String),
    FlagCleared(String),
    /// Another quest reached a stage, or ended (with this outcome, if given).
    QuestStage { quest: QuestId, stage: StageId },
    QuestEnded { quest: QuestId, outcome: Option<Outcome> },
    /// Every objective of the stage is done (if objectives are approved).
    ObjectivesDone,
    /// Any condition at all becomes true (state). The escape hatch.
    When(Condition),
    /// Only actions move it on: `Action::SetQuestStage`.
    Manual,
}

/// Which NPCs a people trigger counts.
pub enum Who {
    Person(String),                         // by key
    MemberOf(FactionId),                    // or of a faction below it
    Role { faction: FactionId, role: RoleId },
    Any,
}
```

`Killed` and `Attacked` carry a count ("kill three of the Feln bandits"),
counted from when the stage was entered and kept in the quest's state.

### Quest state (runtime, saved)

```rust
pub struct QuestState {
    pub stage: String,
    pub started: u64,                 // world minute it started
    pub path: Vec<(String, u64)>,     // every stage visited, with its minute
    pub stage_minutes: u64,           // at this stage, not counting paused time
    pub quest_minutes: u64,           // since the start, not counting paused time
    pub last_tick: u64,               // when the two clocks were brought up to date
    pub counts: BTreeMap<String, u32>, // "exit-<n>" / "objective-<n>": kills so far
    pub objectives: BTreeSet<String>,  // keys of this stage's done objectives
    pub outcome: Option<Outcome>,
    pub known: bool,                   // false while unseen
}
```

`World` gains `quests: Vec<QuestDef>` (loaded) and
`quest_state: BTreeMap<QuestId, QuestState>` (only quests that have started),
plus `topics` (below). `path` is the record of the player's choices, which
later dialogue can read (`Condition::QuestVisited`).

### Starting a quest

```rust
pub enum Start {
    /// Started by `Action::StartQuest` (a dialogue choice, another quest).
    Manual,
    /// Starts by itself the first time this trigger fires.
    On(Trigger),
    /// Running from the start of the game.
    AtStart,
}
```

A quest that has not started can still attach **offer topics** (see below),
so an NPC can offer it in conversation without the NPC's file knowing.

### Unseen quests

Quests can run, branch and fail without the player ever being told
(decided). A quest with `hidden: true` starts unknown (`known: false`).
While unknown:

- it runs exactly like any other quest: triggers, exits, objectives, topics,
  kind rules, endings;
- its stages write no journal lines and the log does not list it;
- its events are raised as usual, with `known: false` on them, so a front end
  can choose not to show them and tests can still see them.

A stage with `reveal: true`, or the action `RevealQuest`, makes it known. The
log then shows it at its current stage, with the stages already passed
summarised from `path` ("You learn that the ledger was burned ten days
ago"). A hidden quest that ends while unknown stays out of the log, but its
outcome is recorded and conditions can read it, so the world can remember
what the player missed. This is how factions act behind the player's back:
a Line's scheme is a hidden quest that advances on dates and other quests'
outcomes, and the player may only meet its ending.

A Main quest is never hidden once started (kind rule).

### How progress runs

After every successful `World::apply` and every `World::advance`:

1. Collect the events just raised.
2. For each quest that has not started and has `Start::On`, test its trigger.
3. For each running quest, test the exits of its current stage in order.
   An event trigger tests the collected events; a state trigger tests the
   world. The first exit whose trigger fires and whose guard holds is taken:
   run its actions, leave the stage (detach its topics), enter the next
   (write its journal line, run `on_enter`, attach its topics).
4. Taking an exit raises events of its own (`QuestStageChanged`, actions'
   events). Repeat from 2 with only the new events, at most 16 rounds, so
   one quest can wake another and a loop cannot hang the game. Hitting the
   bound is a loader warning when the editor can foresee it and an event
   (`QuestLoopStopped`) when it cannot.

The order is fixed (quests in file order, exits in list order), so replay is
exact. Time-based triggers are tested at each check, and `advance` already
breaks into steps for pause hooks; quests add one pause hook so a `Date` or
`StageAge` trigger lands on its minute even inside a long wait.

New events: `QuestStarted`, `QuestStageChanged { quest, from, to }`,
`QuestEnded { quest, outcome }`, `QuestRevealed`, `TopicAdded`,
`TopicRemoved`, `QuestLoopStopped`.

### New actions

Added to `dialogue::Action`, so dialogue, item effects and quest stages can
all use them:

- `StartQuest(QuestId)`, `SetQuestStage { quest, stage }` (a hard jump, for
  the rare case), `RevealQuest(QuestId)`, `FailQuest(QuestId)`.
- `Signal { quest, name }`: fires the `Signal` trigger.
- `AddTopic { person, topic }`, `RemoveTopic { person, topic }`.
- `JoinFaction { faction, role }`, `LeaveFaction(faction)`.

### New conditions

- `QuestAt { quest, stage }`, `QuestRunning(quest)`,
  `QuestEnded { quest, outcome: Option<Outcome> }`, `QuestVisited { quest, stage }`.
- `HasTopic(topic)`: the NPC has a topic attached.
- `PlayerInFaction(faction)`: today's `IsWithin` asks about the NPC.

### Conditions without an NPC

A quest guard runs with no NPC. Proposed: `Condition::holds` takes
`Option<PersonId>`; NPC-relative conditions (`Attitude`, `IsFollower`,
`NpcHas`, ...) are false without one. Quest guards that need an NPC name one
with a new wrapper `About { person, cond }`, which also lets a dialogue ask
about someone other than the speaker. The loader warns on an NPC-relative
condition used bare in a quest.

### New commands and what they raise

- `JoinFaction { faction, role }`: the player gains the faction as a secondary
  faction, with a role or the default one. Refused unless `joinable` and
  active. Raises `JoinedFaction`. `LeaveFaction` likewise.
- `FormFaction { key, name, kind, parent }`: **a stub for now** (decided).
  It adds a faction to the world's table with the player as head and raises
  `FactionFormed`, which is all the trigger needs. Everything else (hostility
  toward the new faction, its roles, recruiting members, what forming costs,
  who may form what) is left for its own design with Act 2. A save keeps the
  formed faction, since the world's faction table already serializes.
- `AbandonQuest(QuestId)`: only for quests whose kind allows it (Side).
- `Kill { person, by }` and `Attack { person, by }`: placeholders until
  combat exists (decided). A killed person gets `dead: true` on `Person`, leaves
  residents and schedules, and can no longer be talked to. Attack and kill
  also record the matching crime (`assault`, `murder`) through the existing
  crime code. The `StartCombat` action raises `Attacked` for the speaker.

## Dialogue topics

### The problem

A tree chooses its opening by the first entry whose condition holds. Every
new situation means a new entry and a new start node that repeats the usual
choices, and the conditions multiply: Maikah already has four entries for
three flags. A quest that needs one extra line with an innkeeper would today
need a copy of the innkeeper's start node.

### The change

A **topic** is a choice that is not in any node of the NPC's tree but is
**attached** to the NPC at runtime. Attached topics are offered at the NPC's
**hub nodes**, after the node's own choices, while the topic's own `when`
holds.

```rust
pub struct Topic {
    pub key: String,          // unique in its file: "ledger-ask"
    /// The choice itself: text, when, actions, next.
    pub choice: Choice,
    /// Show it where? Default: every hub.
    #[serde(default)]
    pub at: TopicPlace,
    /// Remove it once said.
    #[serde(default)]
    pub once: bool,
}

pub enum TopicPlace { Hubs, Node(String), Opening }
```

- **Hub nodes.** A node gains `hub: bool`. Every node an entry opens at is a
  hub without saying so, which covers most trees with no change to the data.
  The author marks any other node ("what else did you want?") as a hub.
- **Where topics live.** **Quest dialogue lives in the quest file**
  (decided): every topic and node a quest adds to any NPC is written there,
  under the NPC it belongs to, so a quest is read and written in one place.
  A person's file may also hold its own topics, for dynamic lines that belong
  to no quest ("ask about the flood" once the flood happens). A topic's full
  id is `quest/key` or `person/key`.
- **Attaching.** Three ways, all ending in the same state on the world,
  `topics: BTreeMap<PersonId, BTreeSet<TopicId>>`:
  1. A stage lists `topics: [(person: "prefect-klate", topic: "ledger-ask")]`.
     Entering the stage attaches them; leaving detaches them. No flags needed.
  2. The actions `AddTopic` and `RemoveTopic`, from any dialogue, item or stage.
  3. **Flag-bound topics:** a topic in a person's file can say
     `while_flag: "flood-came"`; it is attached exactly while the flag is set.
     This is the literal "flags set or remove specific dialogue options on an
     NPC", and needs no action at all.
- **Where a topic leads.** Its `next` is a node of the NPC's tree, a node of
  the quest's own `dialogue` (keys `quest/node`), `None` to end, or the new
  value **`<back>`**, which returns to the hub it was chosen from. A quest's own
  nodes may also end in `<back>`. So a quest can add a three-node exchange to
  an innkeeper and return to the innkeeper's normal talk afterwards, with the
  innkeeper's file untouched.
- **Openings.** `TopicPlace::Opening` makes the topic's node the conversation's
  opening while it is attached, ahead of the tree's entries. This is for "the
  Prefect stops you as soon as you speak": urgent, quest-driven greetings.
  When several openings are attached, the one attached most recently wins.
- **The default tree** (NPCs with only flat lines) has one hub, `start`, so
  topics work for every NPC, scripted or not.

`World::offered_choices` becomes: the node's own choices, then (if the node
is a hub) the attached topics placed there whose `when` holds and that can be
paid for, in the order attached. `Say` on a topic runs its actions, applies
`once`, and follows `next`, remembering the hub for `<back>`.

### What this does to existing trees

Nothing breaks: no data has `hub`, topics or `<back>`, and entry nodes become
hubs by default, which only matters once something is attached. Maikah's
`met` and `pissed-off` entries keep working; the author can later fold the
`met` branches into flag-bound topics where that reads better.

## Loader checks (new `DataError`s and warnings)

- Unknown quest, stage, person, place, site, region, faction, role, topic or
  node keys anywhere in a quest.
- `first` is not a stage; two stages share a key; an ending has exits; a
  stage that is not an ending has no exits (warning: "dead end").
- Stages unreachable from `first` (warning).
- A `Date` trigger before the world's start date (warning: fires at once).
- A topic with `next: "<back>"` placed at `Opening` (no hub to return to).
- A quest whose `Start::On` trigger is a state that already holds at the
  start of the game (warning: starts at once; use `AtStart`).
- NPC-relative conditions used bare in a quest guard (warning).

## Editor: Quests mode

A fourth mode beside People, Factions and World, following the factions
editor's pattern (document, history, plain functions tested without a
screen).

- **Left: the quest list**, grouped by kind, with a filter, a "new quest"
  button that asks for kind and name, and the quest's problems beneath.
- **Overview tab**: key, name, kind (with the faction, follower or region
  picker the kind needs), summary, notes, hidden, start rule.
- **Stages tab**: the stage list on the left; for the selected stage its
  journal line, objective, on-enter actions, attached topics, ending, and
  its exits. Each exit is a row: trigger picker, guard (the existing
  condition widget), actions (the existing action widget), and a "to" combo
  of stage keys with "new stage..." at the bottom, so a branch can be
  sketched in one motion.
- **Graph tab**: the stages as boxes and the exits as labelled arrows, laid
  out left to right by distance from `first`, endings coloured by outcome.
  Clicking a box selects the stage in the Stages tab; dragging from a box's
  edge to another makes an exit (trigger `Manual` until set). Positions are
  saved in the quest file's editor section so a hand layout sticks.
- **Dialogue tab**: the quest's topics and nodes, edited with the same
  widgets as the People mode's Dialogue tab, plus a picker for which NPC each
  topic attaches to.
- **Test tab**: a sandbox world (as the dialogue test pane builds one) with
  the quest started at a chosen stage. Buttons fire any trigger by hand
  ("enter Klate", "kill the Prefect", "pass 10 days"), talk to any NPC the
  quest touches, and a log shows each transition taken and why. "Play from
  start" runs the real start rule.
- **In People mode**, the Dialogue tab gains a read-only "Topics from quests"
  list for that person, with a link to each quest, and the test pane gains a
  "topics attached" checklist beside its flags.
- **In the CLI**, `varif-cli quests` lists quests and their state, and
  `varif-cli quest-check` runs the loader checks, for quick use away from
  the editor.

## Build order (once approved)

1. Core types and loading: `QuestDef`, stages, objectives, triggers,
   `data/quests/`, loader checks. Tests with a small example quest.
2. The runner: quest state, objectives, the check after `apply` and
   `advance`, events, new actions and conditions, kind rules, unseen quests,
   abandoning. Replay tests.
3. Topics: hubs, attaching, `back`, openings, flag-bound topics; existing
   dialogue tests must pass unchanged.
4. Missing world hooks: join/leave faction, the `FormFaction` stub,
   kill/attack placeholders, `dead`.
5. Editor: Quests mode (list, overview, stages, dialogue), then the graph,
   then the test bench; People mode additions.
6. One real quest from Act 1 written end to end in the editor as the
   acceptance test (the author picks which).

Each step is its own commit, with tests, in one PR unless it grows too big.

## Decided (Casimir, 2026-12-05)

1. **Objectives:** a stage can hold several objectives, done in any order.
2. **Quest dialogue** for every NPC a quest touches lives in the quest file.
3. **Death and combat:** placeholders (`dead`, `Kill`, `Attack`) are fine
   until combat exists.
4. **Forming a faction:** build the `FormFaction` stub now; its real
   behaviour is designed later.
5. **Quest kinds:** Main, Faction, Follower, Region, Side. The kind changes
   how the quest behaves (the kind rules table).
6. **Unseen quests:** quests can run and fail without the player being told.

## Built (2026-12-06)

All seven steps of the build order are in. Where the code differs from the
text above, the code is the reference and this file has been brought in line.

- Quest files: `data/quests/<key>.ron`, loaded by every front end (the web
  builds embed them, as they do people files) and by `check-data`, which
  also prints each quest's warnings.
- A worked example that is checked by a test but not loaded by the game:
  `docs/quests/example-gate-word.ron`. It runs unseen from the start,
  attaches a topic to Hest, branches on what the player tells Syla, and
  fails after three days.
- Still placeholders: `Kill` and `Attack` (no combat yet) and `FormFaction`
  (makes the faction and the headship only).
- Extra warning not in the list above: a quest topic that no stage attaches
  and no action of the quest adds.
