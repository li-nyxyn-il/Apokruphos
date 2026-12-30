//! Errands: people of the company sent out to scout, forage or hunt near the
//! party, who come back when they are done (Casimir, 30 Dec 2026).
//!
//! - **Who and where.** Anyone in the company, the five and the rest alike,
//!   out in the wild. Whoever does not fight does not hunt. They are sent in
//!   a talk ([`crate::Action::SendOut`]) or, several at once, from the
//!   company page.
//! - **While they are out** they do not fight, talk or sit by the fire, and
//!   nobody takes their place among the five. They still eat from the
//!   stores.
//! - **How long.** At least [`SHORTEST_MINUTES`] of the game's time, and by
//!   chance longer, a hunt the likeliest ([`Task::longer_chance`]): it is
//!   real work (Casimir, 30 Dec 2026). Whatever moves the game's clock counts:
//!   walking, travelling, making camp, sleeping, and in real time standing
//!   still too. Standing still in the turn-based clock does not, so the
//!   player can wait for them ([`Command::WaitForErrand`]).
//! - **What is seen of it.** They run out and, once they are done, run in
//!   again at [`RUN_CELLS_PER_SECOND`], counted on [`World::idle_clock`],
//!   which also runs while the turn-based clock waits. They find the party
//!   wherever it is by then. When hours went by at once they are simply back.
//! - **What they find** is really there. The bubble the party stands in
//!   plans the errand on its own ground ([`Bubble::plan_errand`]): the props
//!   foragers gather, the springs, and the groups of game that roam there.
//!   What they took is gone, as if the player had taken it. With no bubble
//!   nobody can tell what is out there, and they come back with nothing.
//! - **Coming back** ([`World::settle_errands`]) waits for a talk or a fight
//!   to end.
//!
//! ASSUMPTION: every number and all words are PLACEHOLDER.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::bubble::{Bubble, WorldGen};
use crate::captivity::CaptiveOption;
use crate::chunk::{cell_walkable, cells_join, WATER};
use crate::command::{AdvanceKind, Command, CommandError, Event};
use crate::dialogue::{Action, Choice, Condition};
use crate::evening::RoadAhead;
use crate::gather::{gather_book, Gathered, Supply};
use crate::ids::PersonId;
use crate::marks::{MapMark, MarkedSpot};
use crate::mob::{mob, Family, MobId};
use crate::rng::{derive, roll_chance};
use crate::roam::{day_number, is_cleared, spawn_chunk, spawn_game, MobInstance};
use crate::skills::Skill;
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::text::person_name;
use crate::world::World;

/// How fast they go, in cells a second.
pub const RUN_CELLS_PER_SECOND: f32 = 2.5;
/// How far foragers go from the party, in cells.
pub const FORAGE_RADIUS: i32 = 40;
/// How far scouts and hunters go, in chunks from the party's own.
pub const SEARCH_CHUNKS: i32 = 3;
/// How many props each forager gathers from.
pub const SOURCES_EACH: usize = 3;
/// How many flasks each forager can fill.
pub const FLASKS_EACH: u32 = 10;
/// The chance a hunter brings an animal down, and what each rank of the bow
/// adds, in percent.
pub const HUNT_CHANCE: u32 = 55;
pub const HUNT_CHANCE_A_RANK: u32 = 8;
/// How long every errand takes at least, and at most, in game minutes.
pub const SHORTEST_MINUTES: u64 = 30;
pub const LONGEST_MINUTES: u64 = 90;
/// It may take this much longer, again and again ([`Task::longer_chance`]).
const LONGER_BY: u64 = 10;
/// The last of the way back that they are seen to run, in cells.
const SEEN_RUNNING_IN: f32 = 40.0;
/// So many minutes late, nobody waits to see them run in.
const LONG_SINCE_DUE: u64 = 5;

const DOMAIN_ERRAND: u64 = 0x4552_5241_4E44_0001;

/// What people are sent out to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Task {
    Scout,
    Forage,
    Hunt,
}

impl Task {
    pub const ALL: [Task; 3] = [Task::Scout, Task::Forage, Task::Hunt];

    /// The chance, in percent, that it takes [`LONGER_BY`] minutes more, and
    /// then as many again.
    fn longer_chance(self) -> u32 {
        match self {
            Task::Forage => 40,
            Task::Scout => 50,
            Task::Hunt => 65,
        }
    }

    /// As in "Send them to scout".
    pub fn verb(self) -> &'static str {
        match self {
            Task::Scout => "scout",
            Task::Forage => "forage",
            Task::Hunt => "hunt",
        }
    }

    fn doing(self) -> &'static str {
        match self {
            Task::Scout => "scouting",
            Task::Forage => "foraging",
            Task::Hunt => "hunting",
        }
    }

    /// What the player says to ask it.
    fn asked(self) -> &'static str {
        match self {
            Task::Scout => "Scout the country round us.",
            Task::Forage => "See what you can forage near here.",
            Task::Hunt => "Go and hunt us something.",
        }
    }
}

/// Something an errand found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Finding {
    /// A prop to gather from.
    Source {
        cell: WorldCell,
        prop: String,
        supply: Supply,
    },
    /// Water to fill flasks at.
    Water { cell: WorldCell },
    /// A group of game. Hunters bring down `killed` of them.
    Game {
        mob: MobId,
        cell: WorldCell,
        home: ChunkCoord,
        killed: u32,
    },
    /// Beasts that hunt.
    Danger { mob: MobId, cell: WorldCell },
    /// How the road is today.
    Road(RoadAhead),
}

/// Where an errand goes and what it finds, as the ground has it when they
/// set out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrandPlan {
    /// The way there, a point every few cells, from where they set out.
    pub way: Vec<WorldCell>,
    /// How far they go past its end, beyond the ground that is built.
    pub beyond: u32,
    pub finds: Vec<Finding>,
}

/// Some of the company on their way to do something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Errand {
    pub people: Vec<PersonId>,
    pub task: Task,
    /// When they set out, on [`World::idle_clock`].
    pub left_at: u64,
    /// When they set out, and when they are done, in minutes of the game's
    /// clock ([`World::absolute_minute`]).
    pub set_out: u64,
    pub done: u64,
    /// When they came in sight again, on [`World::idle_clock`].
    #[serde(default)]
    pub in_sight: Option<u64>,
    /// `None` until the ground has been asked.
    #[serde(default)]
    pub plan: Option<ErrandPlan>,
}

/// Where someone on an errand is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ErrandLeg {
    /// This share of the way there, 0 to 1.
    Going(f32),
    /// Past the end of the way, or busy at it, for so many seconds.
    There(f32),
    /// On the way back, with this share of the way still to go.
    Returning(f32),
}

impl Errand {
    /// How long the way is, in cells.
    fn length(&self) -> f32 {
        let way = self.plan.iter().flat_map(|plan| plan.way.windows(2));
        way.map(|w| far(w[0], w[1]).sqrt()).sum()
    }

    fn seconds_on_the_way(&self) -> f32 {
        self.length() / RUN_CELLS_PER_SECOND
    }

    /// How many seconds they are seen to run in.
    fn seconds_running_in(&self) -> f32 {
        self.length().min(SEEN_RUNNING_IN) / RUN_CELLS_PER_SECOND
    }

    /// Where they are at `clock`, which may be between two seconds of
    /// [`World::idle_clock`].
    pub fn whereabouts(&self, clock: f64) -> ErrandLeg {
        let one_way = self.seconds_on_the_way().max(0.1);
        if let Some(since) = self.in_sight {
            let left = self.seconds_running_in() - (clock - since as f64) as f32;
            return ErrandLeg::Returning((left / one_way).clamp(0.0, 1.0));
        }
        let gone = (clock - self.left_at as f64) as f32;
        if gone < one_way {
            ErrandLeg::Going((gone / one_way).max(0.0))
        } else {
            ErrandLeg::There(gone - one_way)
        }
    }

    /// What happens to them next at `minute` of the game's clock and `clock`
    /// of the idle clock, if it is time.
    fn next(&self, minute: u64, clock: u64) -> Option<Next> {
        let late = minute.checked_sub(self.done)?;
        let runs = self.seconds_running_in().ceil() as u64;
        let there = self.in_sight.is_some_and(|since| clock >= since + runs);
        if there || late >= LONG_SINCE_DUE || runs == 0 {
            return Some(Next::Back);
        }
        self.in_sight.is_none().then_some(Next::InSight)
    }
}

/// What is next for an errand that is done.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    /// They come in sight, running.
    InSight,
    /// They are with the party.
    Back,
}

fn far(a: WorldCell, b: WorldCell) -> f32 {
    let (x, y) = ((a.x - b.x) as f32, (a.y - b.y) as f32);
    x * x + y * y
}

impl World {
    /// The errand `id` is out on.
    pub fn errand_of(&self, id: PersonId) -> Option<&Errand> {
        let mut errands = self.errands.iter();
        errands.find(|errand| errand.people.contains(&id))
    }

    pub(crate) fn is_out(&self, id: PersonId) -> bool {
        self.errand_of(id).is_some()
    }

    /// Whether anyone can be sent out from here.
    pub fn may_send(&self) -> Result<(), CommandError> {
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        if !self.in_the_wild() {
            return Err(CommandError::NotInTheWild);
        }
        Ok(())
    }

    /// Why `id` can't be sent to do `task`, if they can't.
    fn may_go(&self, id: PersonId, task: Task) -> Result<(), CommandError> {
        let known = self.person(id).filter(|person| {
            person.in_party && !person.dead && person.captive.is_none() && !person.is_player()
        });
        let person = known.ok_or(CommandError::NotInParty(id))?;
        if self.is_out(id) {
            return Err(CommandError::OnAnErrand(id));
        }
        if task == Task::Hunt && person.noncombatant {
            return Err(CommandError::DoesNotHunt(id));
        }
        Ok(())
    }

    /// [`Command::SendOut`].
    pub(crate) fn send_out(
        &mut self,
        people: &[PersonId],
        task: Task,
    ) -> Result<Vec<Event>, CommandError> {
        self.may_send()?;
        let mut sent = people.to_vec();
        sent.sort();
        sent.dedup();
        if sent.is_empty() {
            return Err(CommandError::NobodySent);
        }
        for &id in &sent {
            self.may_go(id, task)?;
        }
        let set_out = self.absolute_minute();
        let longer = (0..(LONGEST_MINUTES - SHORTEST_MINUTES) / LONGER_BY)
            .take_while(|&more| {
                let key = [3, set_out, sent[0].0.into(), more];
                let draw = derive(self.game_seed(), DOMAIN_ERRAND, &key);
                roll_chance(draw, task.longer_chance())
            })
            .count() as u64;
        self.errands.push(Errand {
            people: sent.clone(),
            task,
            left_at: self.idle_clock,
            set_out,
            done: set_out + SHORTEST_MINUTES + longer * LONGER_BY,
            in_sight: None,
            plan: None,
        });
        Ok(vec![Event::SentOut { people: sent, task }])
    }

    /// [`Command::PlanErrand`]: `plan` is the ground's answer for the errand
    /// `leader` is on.
    pub(crate) fn plan_errand(
        &mut self,
        leader: PersonId,
        plan: ErrandPlan,
    ) -> Result<Vec<Event>, CommandError> {
        let mut errands = self.errands.iter_mut();
        let errand = errands
            .find(|errand| errand.plan.is_none() && errand.people.contains(&leader))
            .ok_or(CommandError::NoErrand(leader))?;
        errand.plan = Some(plan);
        Ok(Vec::new())
    }

    /// What is next for `errand` now.
    fn next_of(&self, errand: &Errand) -> Option<Next> {
        errand.next(self.absolute_minute(), self.idle_clock)
    }

    /// Whether anyone who is done can come in sight, or up to the party, now.
    pub fn errands_due(&self) -> bool {
        self.fight.is_none()
            && self.conversation.is_none()
            && self.errands.iter().any(|e| self.next_of(e).is_some())
    }

    /// Whom [`Command::WaitForErrand`] waits for: the next to be done.
    fn next_to_be_done(&self) -> Option<&Errand> {
        let now = self.absolute_minute();
        let busy = self.errands.iter().filter(|errand| errand.done > now);
        busy.min_by_key(|errand| errand.done)
    }

    /// [`Command::WaitForErrand`]. They run in once it is over.
    pub(crate) fn wait_for_errand(&mut self) -> Result<Vec<Event>, CommandError> {
        let errand = self.next_to_be_done().ok_or(CommandError::NobodyOut)?;
        let people = errand.people.clone();
        let minutes = errand.done - self.absolute_minute();
        let moved = self.advance(minutes as u32, AdvanceKind::Pass);
        let minutes = moved.minutes;
        let mut events = vec![Event::WaitedFor { people, minutes }];
        events.extend(moved.events);
        Ok(events)
    }

    /// Everyone who is done with their errand comes back with what they
    /// found, or comes in sight first. Run after every command, and by
    /// [`Command::MeetErrands`].
    pub(crate) fn settle_errands(&mut self, events: &mut Vec<Event>) {
        if self.errands.is_empty() {
            return;
        }
        // Whoever left the company, or was taken with it, is on none.
        let held = self.is_held();
        let people = &self.people;
        for errand in &mut self.errands {
            errand
                .people
                .retain(|id| !held && people[id.index()].in_party && !people[id.index()].dead);
        }
        self.errands.retain(|errand| !errand.people.is_empty());
        if !self.errands_due() {
            return;
        }
        for mut errand in std::mem::take(&mut self.errands) {
            match self.next_of(&errand) {
                Some(Next::Back) => {
                    let back = self.come_back(errand);
                    events.push(back);
                    continue;
                }
                Some(Next::InSight) => errand.in_sight = Some(self.idle_clock),
                None => {}
            }
            self.errands.push(errand);
        }
    }

    fn come_back(&mut self, errand: Errand) -> Event {
        let mut got: BTreeMap<Supply, u32> = BTreeMap::new();
        let mut seen = Vec::new();
        let finds = errand.plan.map(|plan| plan.finds).unwrap_or_default();
        let flasks = FLASKS_EACH.saturating_mul(errand.people.len() as u32);
        for find in finds {
            match (&find, errand.task) {
                (_, Task::Scout) => {
                    self.mark_find(&find);
                    seen.push(find);
                }
                (Finding::Source { cell, prop, supply }, _) => {
                    if let Some(count) = self.take_source(*cell, prop, *supply) {
                        *got.entry(*supply).or_default() += count;
                    }
                }
                (Finding::Water { .. }, _) => {
                    got.insert(Supply::Water, self.empty_flasks().min(flasks));
                }
                (
                    Finding::Game {
                        mob: kind,
                        home,
                        killed,
                        ..
                    },
                    _,
                ) => {
                    // The player may have met them first.
                    if *killed > 0 && !is_cleared(self, *home) {
                        let meat = mob(kind).map_or(0, |def| def.meat);
                        *got.entry(Supply::Food).or_default() += meat.saturating_mul(*killed);
                        self.cleared.insert(*home, day_number(self.date));
                    }
                    seen.push(find);
                }
                (Finding::Danger { .. } | Finding::Road(_), _) => {}
            }
        }
        let mut brought = Vec::new();
        for (supply, count) in got {
            let room = self.party_load_limit().saturating_sub(self.party_load());
            let count = count.min(room);
            if count > 0 {
                self.carry_in(supply, count);
                brought.push((supply, count));
            }
        }
        Event::CameBack {
            people: errand.people,
            task: errand.task,
            brought,
            seen,
        }
    }

    /// Takes what the prop on `cell` gives of `supply`, if it still does.
    fn take_source(&mut self, cell: WorldCell, prop: &str, supply: Supply) -> Option<u32> {
        let source = self.sources(cell, prop).find(|s| s.supply == supply)?;
        self.gathered.push(Gathered {
            cell,
            supply,
            until: self.absolute_minute()
                + u64::from(source.regrows) * u64::from(crate::MINUTES_PER_DAY),
        });
        Some(source.count)
    }

    /// Marks what a scout found on the map, in place of the last such mark.
    fn mark_find(&mut self, find: &Finding) {
        let (key, name, cell) = match find {
            Finding::Water { cell } => ("scouted-water", "Water".to_string(), cell),
            Finding::Game { mob, cell, .. } => ("scouted-game", name_of(mob), cell),
            Finding::Danger { mob, cell } => ("scouted-danger", name_of(mob), cell),
            Finding::Source { .. } | Finding::Road(_) => return,
        };
        let mark = MapMark {
            key: key.to_string(),
            name,
            at: MarkedSpot::Cell(*cell),
        };
        self.known.marks.insert(mark.key.clone(), mark);
    }

    /// What the player can ask of `id` in a talk: the errands they can go on.
    pub(crate) fn errand_choices(&self, id: PersonId) -> Vec<Choice> {
        if self.may_send().is_err() {
            return Vec::new();
        }
        let tasks = Task::ALL.into_iter();
        tasks
            .filter(|&task| self.may_go(id, task).is_ok())
            .map(|task| Choice {
                text: task.asked().to_string(),
                when: Condition::Always,
                actions: vec![Action::SendOut(task)],
                next: None,
            })
            .collect()
    }

    /// Who is out, a line for each errand.
    pub(crate) fn errand_lines(&self) -> Vec<String> {
        let line = |errand: &Errand| {
            let is = if errand.people.len() == 1 {
                "is"
            } else {
                "are"
            };
            let names = self.names_text(&errand.people);
            let doing = errand.task.doing();
            match self.absolute_minute().saturating_sub(errand.set_out) {
                0 => format!("{names} {is} out {doing}."),
                1 => format!("{names} {is} out {doing}, gone a minute."),
                minutes => format!("{names} {is} out {doing}, gone {minutes} minutes."),
            }
        };
        self.errands.iter().map(line).collect()
    }

    /// The company page's choices: to wait for whoever is out, and to send
    /// the five, or the rest, as one.
    pub(crate) fn errand_options(
        &self,
        going: &[PersonId],
        company: &[PersonId],
    ) -> Vec<CaptiveOption> {
        let wait = self.next_to_be_done().map(|errand| {
            let names = self.names_text(&errand.people);
            let is = if errand.people.len() == 1 {
                "is"
            } else {
                "are"
            };
            CaptiveOption {
                label: format!("Wait here until {names} {is} back"),
                command: Command::WaitForErrand,
                why_not: None,
            }
        });
        let mut options: Vec<CaptiveOption> = wait.into_iter().collect();
        if !self.in_the_wild() {
            return options;
        }
        let rest: Vec<PersonId> = company
            .iter()
            .copied()
            .filter(|id| !going.contains(id))
            .collect();
        for (whom, group) in [("those who go with you", going), ("the rest", &rest)] {
            for task in Task::ALL {
                let mut people = group.to_vec();
                people.retain(|id| self.may_go(*id, task).is_ok());
                if people.is_empty() {
                    continue;
                }
                let whom = match people.as_slice() {
                    [one] => person_name(self, *one),
                    _ => whom,
                };
                options.push(CaptiveOption {
                    label: format!("Send {whom} to {}", task.verb()),
                    command: Command::SendOut { people, task },
                    why_not: self.may_send().err().map(|why| why.to_string()),
                });
            }
        }
        options
    }
}

fn name_of(kind: &MobId) -> String {
    mob(kind).map_or_else(|| kind.as_str().to_string(), |def| def.name.clone())
}

/// What came of an errand, told. PLACEHOLDER words.
pub(crate) fn back_words(
    world: &World,
    people: &[PersonId],
    task: Task,
    brought: &[(Supply, u32)],
    seen: &[Finding],
) -> String {
    let names = world.names_text(people);
    let mut words = format!("{names} came back from {}.", task.doing());
    let things: Vec<String> = brought
        .iter()
        .map(|&(supply, count)| supply.counted(count))
        .collect();
    let game = seen.iter().find_map(|find| match find {
        Finding::Game { mob, killed, .. } => Some((name_of(mob).to_lowercase(), *killed)),
        _ => None,
    });
    match (task, things.as_slice(), game) {
        (Task::Scout, ..) => {}
        (Task::Hunt, [], Some((game, _))) => {
            words.push_str(&format!(" They found {game}, and it got away."));
        }
        (Task::Hunt, [], None) => words.push_str(" There was no game to be found."),
        (_, [], _) => words.push_str(" They brought nothing."),
        (_, [one], _) => words.push_str(&format!(" They brought {one}.")),
        (_, [first @ .., last], _) => {
            words.push_str(&format!(" They brought {} and {last}.", first.join(", ")));
        }
    }
    if task == Task::Scout {
        words.push_str(&scouted_words(seen));
    }
    words
}

fn scouted_words(seen: &[Finding]) -> String {
    let mut words = String::new();
    let mut marked = false;
    for find in seen {
        let said = match find {
            Finding::Water { .. } => "There is water near.".to_string(),
            Finding::Game { mob, .. } => format!("There is game: {}.", name_of(mob).to_lowercase()),
            Finding::Danger { mob, .. } => {
                format!("Keep clear of the {}.", name_of(mob).to_lowercase())
            }
            Finding::Road(RoadAhead::Quiet) => "The road is quiet.".to_string(),
            Finding::Road(RoadAhead::Stirring) => "Something is stirring by the road.".to_string(),
            Finding::Road(RoadAhead::Robbers) => "Robbers are waiting on the road.".to_string(),
            Finding::Source { .. } => continue,
        };
        marked |= !matches!(find, Finding::Road(_));
        words.push(' ');
        words.push_str(&said);
    }
    match (words.is_empty(), marked) {
        (true, _) => " There is nothing out there.".to_string(),
        (_, true) => words + " It is marked on your map.",
        _ => words,
    }
}

/// The ground one can walk to from the party, by how each cell was reached.
struct Reached(BTreeMap<WorldCell, WorldCell>);

impl Reached {
    fn from(bubble: &Bubble) -> Reached {
        let start = bubble.party;
        let mut came = BTreeMap::from([(start, start)]);
        let mut queue = VecDeque::from([start]);
        while let Some(at) = queue.pop_front() {
            let Some(here) = bubble.cell(at) else {
                continue;
            };
            for (x, y) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
                let next = at.offset(x, y);
                let Some(there) = bubble.cell(next) else {
                    continue;
                };
                // The party itself may stand where nothing else could.
                let joins = cells_join(here, there) || at == start && cell_walkable(there.1);
                if joins && !came.contains_key(&next) {
                    came.insert(next, at);
                    queue.push_back(next);
                }
            }
        }
        Reached(came)
    }

    /// `cell`, or a cell beside it, that can be walked to.
    fn beside(&self, cell: WorldCell) -> Option<WorldCell> {
        [(0, 0), (0, -1), (1, 0), (0, 1), (-1, 0)]
            .into_iter()
            .map(|(x, y)| cell.offset(x, y))
            .find(|cell| self.0.contains_key(cell))
    }

    /// The nearest to `cell` one can walk to.
    fn towards(&self, cell: WorldCell) -> WorldCell {
        let near = |a: &&WorldCell, b: &&WorldCell| far(**a, cell).total_cmp(&far(**b, cell));
        self.0.keys().min_by(near).copied().unwrap_or(cell)
    }

    /// The way to `to`, a point every few cells.
    fn way(&self, to: WorldCell) -> Vec<WorldCell> {
        let mut way = vec![to];
        let mut at = to;
        while let Some(&before) = self.0.get(&at).filter(|&&before| before != at) {
            at = before;
            way.push(at);
        }
        way.reverse();
        let last = way.len() - 1;
        let kept = way.iter().enumerate();
        kept.filter(|(i, _)| i % 4 == 0 || *i == last)
            .map(|(_, cell)| *cell)
            .collect()
    }
}

impl Bubble {
    /// What the errand `leader` is on finds from here, for
    /// [`Command::PlanErrand`]. `None` when it has a plan, or there is none.
    pub fn plan_errand(
        &self,
        world: &World,
        gen: &WorldGen,
        leader: PersonId,
    ) -> Option<ErrandPlan> {
        let errand = world.errand_of(leader).filter(|e| e.plan.is_none())?;
        let reached = Reached::from(self);
        let finds = match errand.task {
            Task::Forage => self.forage(world, gen, &reached, errand.people.len()),
            Task::Scout => self.scout(world, gen),
            Task::Hunt => {
                let game = self
                    .groups(world, gen)
                    .into_iter()
                    .find(|group| is_game(group));
                game.map(|group| self.hunted(world, errand, &group))
                    .into_iter()
                    .collect()
            }
        };
        let cells = finds.iter().filter_map(|find| match find {
            Finding::Source { cell, .. }
            | Finding::Water { cell }
            | Finding::Game { cell, .. }
            | Finding::Danger { cell, .. } => Some(*cell),
            Finding::Road(_) => None,
        });
        // With nothing found they looked some way off all the same.
        let nowhere = || {
            let draw = derive(self.seed, DOMAIN_ERRAND, &[1, world.idle_clock]);
            let (x, y) = [(0, -1), (1, 0), (0, 1), (-1, 0)][(draw % 4) as usize];
            self.party.offset(x * FORAGE_RADIUS, y * FORAGE_RADIUS)
        };
        let to = cells
            .max_by(|a, b| far(*a, self.party).total_cmp(&far(*b, self.party)))
            .unwrap_or_else(nowhere);
        let end = reached.beside(to).unwrap_or_else(|| reached.towards(to));
        Some(ErrandPlan {
            way: reached.way(end),
            beyond: far(end, to).sqrt() as u32,
            finds,
        })
    }

    /// What so many `foragers` gather: the nearest of what the party has the
    /// fewest days of, then of the next, and so on round.
    fn forage(
        &self,
        world: &World,
        gen: &WorldGen,
        reached: &Reached,
        foragers: usize,
    ) -> Vec<Finding> {
        let around = -FORAGE_RADIUS..=FORAGE_RADIUS;
        let mut cells: Vec<WorldCell> = around
            .clone()
            .flat_map(|y| around.clone().map(move |x| (x, y)))
            .map(|(x, y)| self.party.offset(x, y))
            .filter(|cell| reached.beside(*cell).is_some())
            .collect();
        cells.sort_by(|a, b| far(*a, self.party).total_cmp(&far(*b, self.party)));
        let mut water = None;
        let mut sources: BTreeMap<Supply, VecDeque<Finding>> = BTreeMap::new();
        for cell in cells {
            if self.is_water(gen, cell) {
                water = water.or(Some(Finding::Water { cell }));
                continue;
            }
            let Some(prop) = self.prop_on(gen, cell) else {
                continue;
            };
            for source in world.sources(cell, prop) {
                let find = Finding::Source {
                    cell,
                    prop: prop.to_string(),
                    supply: source.supply,
                };
                sources.entry(source.supply).or_default().push_back(find);
            }
        }
        let stores = world.stores();
        let mut order = [
            (stores.food_days, Supply::Food),
            (stores.fire_nights, Supply::Wood),
        ];
        order.sort_by_key(|(days, _)| *days);
        let mut finds: Vec<Finding> = water
            .filter(|_| world.empty_flasks() > 0)
            .into_iter()
            .collect();
        let most = finds.len() + foragers * SOURCES_EACH;
        while finds.len() < most {
            let before = finds.len();
            for (_, supply) in order {
                let next = sources.get_mut(&supply).and_then(VecDeque::pop_front);
                finds.extend(next.filter(|_| finds.len() < most));
            }
            if finds.len() == before {
                break;
            }
        }
        finds
    }

    /// Water, game, beasts that hunt, and the road, the nearest of each.
    fn scout(&self, world: &World, gen: &WorldGen) -> Vec<Finding> {
        let mut water: Option<WorldCell> = None;
        self.each_chunk(gen, |chunk| {
            let side = CHUNK_SIZE as u32;
            for (x, y) in (0..side).flat_map(|y| (0..side).map(move |x| (x, y))) {
                let cell = chunk.coord.cell(x, y);
                let nearer = water.is_none_or(|w| far(cell, self.party) < far(w, self.party));
                if nearer && water_in(chunk, gen, cell) {
                    water = Some(cell);
                }
            }
        });
        let groups = self.groups(world, gen);
        let game = groups.iter().find(|group| is_game(group));
        let danger = groups.iter().find(|group| is_danger(group));
        let mut finds: Vec<Finding> = Vec::new();
        finds.extend(water.map(|cell| Finding::Water { cell }));
        finds.extend(game.map(|group| Finding::Game {
            mob: group[0].def.clone(),
            cell: group[0].cell,
            home: group[0].home,
            killed: 0,
        }));
        finds.extend(danger.map(|group| Finding::Danger {
            mob: group[0].def.clone(),
            cell: group[0].cell,
        }));
        finds.extend(world.road_ahead().map(Finding::Road));
        finds
    }

    /// What comes of hunting `group`.
    fn hunted(&self, world: &World, errand: &Errand, group: &[MobInstance]) -> Finding {
        let hit = |id: &&PersonId| {
            let sheet = world.person(**id).and_then(|p| p.sheet.as_ref());
            let rank = sheet.map_or(0, |sheet| sheet.skill(Skill::Bow));
            let draw = derive(self.seed, DOMAIN_ERRAND, &[2, errand.left_at, id.0.into()]);
            roll_chance(draw, (HUNT_CHANCE + HUNT_CHANCE_A_RANK * rank).min(95))
        };
        Finding::Game {
            mob: group[0].def.clone(),
            cell: group[0].cell,
            home: group[0].home,
            killed: errand.people.iter().filter(hit).count().min(group.len()) as u32,
        }
    }

    /// Runs `look` on every chunk within [`SEARCH_CHUNKS`] of the party.
    fn each_chunk(&self, gen: &WorldGen, mut look: impl FnMut(&crate::chunk::Chunk)) {
        for y in -SEARCH_CHUNKS..=SEARCH_CHUNKS {
            for x in -SEARCH_CHUNKS..=SEARCH_CHUNKS {
                let coord = ChunkCoord::new(self.centre.x + x, self.centre.y + y);
                match self.chunks.get(&coord) {
                    Some(chunk) => look(chunk),
                    None => look(&gen.chunk(coord)),
                }
            }
        }
    }

    /// The groups of creatures within [`SEARCH_CHUNKS`], the nearest first.
    fn groups(&self, world: &World, gen: &WorldGen) -> Vec<Vec<MobInstance>> {
        // A chunk may hold a band of quiet game besides its group.
        let mut groups: BTreeMap<(ChunkCoord, MobId), Vec<MobInstance>> = BTreeMap::new();
        for creature in &self.mobs {
            let key = (creature.home, creature.def.clone());
            groups.entry(key).or_default().push(creature.clone());
        }
        let day = day_number(world.date);
        self.each_chunk(gen, |chunk| {
            // The bubble knows its own.
            if self.chunks.contains_key(&chunk.coord) || is_cleared(world, chunk.coord) {
                return;
            }
            if let Some(table) = crate::roam::table_of(chunk, gen) {
                for spawn in [spawn_chunk, spawn_game] {
                    let group = spawn(self.seed, day, chunk, table, world.hour as u8);
                    if let Some(first) = group.first() {
                        groups.insert((chunk.coord, first.def.clone()), group);
                    }
                }
            }
        });
        let mut groups: Vec<Vec<MobInstance>> = groups.into_values().collect();
        let near = |group: &[MobInstance]| far(group[0].cell, self.party);
        groups.sort_by(|a, b| near(a).total_cmp(&near(b)));
        groups
    }

    fn is_water(&self, gen: &WorldGen, cell: WorldCell) -> bool {
        self.chunk(cell).is_some_and(|c| water_in(c, gen, cell))
    }

    /// Lets the groups go that somebody hunted down away from the bubble.
    pub fn drop_the_cleared(&mut self, world: &World) {
        self.mobs
            .retain(|creature| !is_cleared(world, creature.home));
    }
}

/// Whether flasks can be filled on `cell`, which is in `chunk`.
fn water_in(chunk: &crate::chunk::Chunk, gen: &WorldGen, cell: WorldCell) -> bool {
    let (x, y) = cell.in_chunk();
    if chunk.flags(x, y) & WATER != 0 {
        return true;
    }
    let prop = chunk.prop(x, y);
    let props = gen.scatter.as_ref().map(|scatter| &scatter.props);
    let prop = prop.and_then(|prop| props?.get(prop));
    prop.is_some_and(|prop| gather_book().is_water(&prop.key))
}

fn is_game(group: &[MobInstance]) -> bool {
    mob(&group[0].def).is_some_and(|def| {
        def.meat > 0
            && matches!(
                def.family,
                Family::Grazer | Family::SmallGame | Family::Bird
            )
    })
}

fn is_danger(group: &[MobInstance]) -> bool {
    mob(&group[0].def).is_some_and(|def| def.family == Family::Predator)
}
