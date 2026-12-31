//! Fights in real time, on the ground where they start (Decided, 30 Dec
//! 2026). They replace the rounds of [`Fight::resolve_round`] piece by
//! piece; what cannot be fought this way yet still goes by rounds
//! ([`crate::World::fight_here`]).
//!
//! The fight itself is the same [`Fight`]: the same fighters, chances, harm,
//! wounds, morale and fates. [`Live`] adds where everyone is on the ground,
//! which way they face and what their weapon is doing, and plays it on a tick
//! at a time ([`Live::tick`]), [`TICKS_PER_SECOND`] to a second.
//!
//! The player's own fighter does what the [`Hand`] of the tick says: the
//! front end moves them, aims and presses. Everyone else has a mind of their
//! own ([`mind`]). A blow is aimed at nobody: when its windup ends it strikes
//! whoever is within the weapon's reach and arc, and skill decides whether it
//! is clean, glances or misses ([`rules::BlowRules`]).
//!
//! Morale, wards and rallying still go by rounds of [`ROUND_SECONDS`], so a
//! tick is a sub-step of the round to every draw. The same hands on the same
//! ground give the same fight.
//!
//! Nobody leaves by an edge, because there is none. Someone who runs stays in
//! the fight until the player lets them go ([`Live::let_go`]); the party is
//! away once everyone after it has fallen far enough behind.

use super::resolve::Blows;
use super::{
    accepts_yield, strike_chance, ActorKey, Cell, CombatEvent, Combatant, Contact, Fight, Grasp,
    MountState, Purpose, Side, Standing, WhiffReason, ROUND_SECONDS, SPEED_NORMAL,
};
use crate::rng::roll_chance;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub mod bouts;
mod grapple;
mod ground;
mod mind;
mod orders;
mod rules;
mod speech;

pub use grapple::Grip;
pub(crate) use ground::Reach;
use ground::{sees, slide, solid};
pub use ground::{Footing, Spot, Way, CELL};
use mind::{Act, Mind};
pub use orders::{Orders, Style, Tell};
pub use rules::{rules, BlowRules, CombatRules, Handling, Paces, COMBAT_FILE};
pub use speech::Words;

pub const TICKS_PER_SECOND: u32 = 20;
/// The ticks of a round. Each is a sub-step to the fight's draws, so they
/// must stay under [`super::OUTSIDE_SUB_STEPS`].
const TICKS_PER_ROUND: u32 = ROUND_SECONDS * TICKS_PER_SECOND;
/// How far someone of speed 16 walks in a tick: 3 cells a second.
const WALK: i64 = 3 * CELL / TICKS_PER_SECOND as i64;
/// How far from its middle a person's body reaches, and how much more for
/// each size over that.
const BODY: i64 = 300;
const BODY_BY_SIZE: i64 = 500;
/// Ticks a press of the button is remembered while the fighter is busy.
const REMEMBERED: u32 = 8;
/// How far to the side of its flight an arrow finds a body, past the body.
const ARROW: i64 = 80;

/// Draws of [`Purpose::Ai`] made on a tick. The planner's own are all made
/// outside the sub-steps, and [`super::D_ACCEPT`] is far from these.
const D_REST: u64 = 101;
const D_GUARD: u64 = 102;
const D_GIVE_UP: u64 = 103;

/// What the player does in one tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hand {
    /// Where they have walked to.
    pub at: Spot,
    /// Where they look.
    pub facing: Way,
    /// They press to strike, or to draw and shoot.
    pub strike: bool,
    /// They keep it pressed: a bow stays drawn until they let go.
    pub hold: bool,
    pub guard: bool,
    pub sprint: bool,
    /// They reach out to take hold of someone, or let go again.
    pub grab: bool,
    /// They begin to say something against spirits.
    pub speak: Option<Words>,
    /// They get down from their horse, and their people with them.
    pub get_down: bool,
}

/// What a body is in the middle of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Doing {
    #[default]
    Ready,
    /// Winding up a blow or drawing a bow, for `left` more of `of` ticks.
    Winding {
        left: u32,
        of: u32,
    },
    /// Getting the weapon back after it.
    Recovering {
        left: u32,
        of: u32,
    },
    Guarding,
    /// Putting one weapon away and taking another in hand.
    Changing {
        left: u32,
        of: u32,
    },
    /// Reaching out to take hold of someone.
    Grabbing {
        left: u32,
        of: u32,
    },
    /// Saying something against spirits.
    Speaking {
        left: u32,
        of: u32,
        what: Words,
    },
}

/// A fighter's body on the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    pub at: Spot,
    pub facing: Way,
    pub doing: Doing,
    pub handling: Handling,
    /// How far it went in the last tick, in 1024ths of a cell.
    pub went: (i64, i64),
    /// Where it stood when the fight began, or was told to stand.
    pub home: Spot,
    /// What the player has told them, for one of the player's people.
    #[serde(default)]
    pub orders: Orders,
    /// Ticks a press is still remembered.
    pressed: u32,
    /// Ticks a bow has been held drawn, and whether it still is.
    #[serde(default)]
    held: u32,
    #[serde(default)]
    holds: bool,
    /// Ticks they still lie where they were thrown.
    #[serde(default)]
    floored: u32,
    mind: Mind,
}

impl Body {
    fn new(at: Spot, facing: Way, handling: Handling) -> Body {
        Body {
            at,
            facing,
            doing: Doing::Ready,
            handling,
            went: (0, 0),
            home: at,
            orders: Orders::default(),
            pressed: 0,
            held: 0,
            holds: false,
            floored: 0,
            mind: Mind::default(),
        }
    }

    /// Whether they keep a bow full drawn.
    pub fn keeps_drawn(&self) -> bool {
        self.held > 0 && matches!(self.doing, Doing::Winding { left: 1, .. })
    }
}

/// An arrow on its way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arrow {
    pub by: ActorKey,
    pub at: Spot,
    pub way: Way,
    /// How far it flies in a tick, and how far it still can.
    speed: i64,
    left: i64,
    /// Those it has already missed.
    passed: BTreeSet<ActorKey>,
}

impl Arrow {
    /// How far it flies in a tick, in 1024ths of a cell.
    pub fn speed(&self) -> i64 {
        self.speed
    }
}

/// A fight in real time: the ground's side of a [`Fight`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Live {
    /// Ticks played.
    pub tick: u64,
    pub bodies: BTreeMap<ActorKey, Body>,
    pub arrows: Vec<Arrow>,
    /// The fighter the player's hand moves.
    pub player: Option<ActorKey>,
    /// Whom the player has hold of.
    #[serde(default)]
    pub grip: Option<Grip>,
    /// The fighters as the round began, and what has happened in it, for the
    /// morale at its end.
    began: BTreeMap<ActorKey, Combatant>,
    happened: Vec<CombatEvent>,
    /// Ticks in a row that everyone after the party has been far behind.
    far: u32,
}

fn radius(fighter: &Combatant) -> i64 {
    BODY + BODY_BY_SIZE * i64::from(fighter.bulk().saturating_sub(1))
}

impl Live {
    /// The fight's ground side as it begins, with everyone where `at` has
    /// them, looking `facing`. `kinds` gives the kind of each weapon in hand
    /// that is known.
    pub fn new(
        fight: &Fight,
        player: Option<ActorKey>,
        at: &BTreeMap<ActorKey, (Spot, Way)>,
        kinds: &BTreeMap<ActorKey, String>,
    ) -> Live {
        let bodies = fight
            .fighters
            .values()
            .filter_map(|fighter| {
                let &(at, facing) = at.get(&fighter.key)?;
                let kind = kinds.get(&fighter.key).map(String::as_str);
                let handling = rules().handling(fighter, kind);
                Some((fighter.key, Body::new(at, facing, handling)))
            })
            .collect();
        Live {
            tick: 0,
            bodies,
            arrows: Vec::new(),
            player,
            grip: None,
            began: fight.fighters.clone(),
            happened: Vec::new(),
            far: 0,
        }
    }

    /// The tick as a sub-step of the round, for draws.
    fn moment(&self) -> u8 {
        (self.tick % u64::from(TICKS_PER_ROUND)) as u8
    }

    /// Lets one tick pass.
    pub fn tick(
        &mut self,
        fight: &mut Fight,
        ground: &dyn Footing,
        hand: Option<&Hand>,
    ) -> Vec<CombatEvent> {
        let mut events = Vec::new();
        if fight.outcome.is_some() {
            return events;
        }
        if self.tick == 0 {
            self.lose_heart(fight);
        }
        self.notice(fight);
        self.forget_the_fallen(fight);
        let acts = self.decide(fight, ground);
        self.take_hand(fight, hand);
        if hand.is_some_and(|hand| hand.get_down) {
            self.get_down(fight, &mut events);
        }
        self.wrestle(fight, ground, hand, &mut events);
        for (key, act) in acts {
            self.act(fight, ground, key, act);
            if act.gives_up {
                self.give_up(fight, key, &mut events);
            }
        }
        self.make_room(fight, ground);
        let blows = self.strike(fight, ground, &mut events);
        let thrown = fight.land(&blows, &mut events);
        self.unhorse(fight, &thrown);
        self.after_blows(fight, &blows, &mut events);
        self.place(fight);
        self.happened.extend(events.iter().cloned());
        self.tick += 1;
        if self.tick.is_multiple_of(u64::from(TICKS_PER_ROUND)) {
            self.turn(fight, &mut events);
        }
        self.get_away(fight, &mut events);
        if fight.outcome.is_none() {
            if let Some(outcome) = fight.check_outcome() {
                fight.outcome = Some(outcome);
                events.push(CombatEvent::FightOver { outcome });
            }
        }
        events
    }

    /// How fast the player can walk now, out of 100 of their usual pace.
    pub fn pace(&self, fight: &Fight, sprint: bool) -> u32 {
        let Some((fighter, body)) = self.player_body(fight) else {
            return 0;
        };
        let pace = &rules().pace;
        if self.grip.is_some() {
            return rules().grapple.pace;
        }
        // Someone on foot walks as they always do; a horse is that much
        // faster than someone hale.
        let (seat, wind) = match fighter.ridden() {
            Some(horse) => (horse.pace * 100 / SPEED_NORMAL, horse.fatigue),
            None => (100, fighter.fatigue),
        };
        let pace = match body.doing {
            Doing::Winding { .. } | Doing::Grabbing { .. } => pace.winding,
            Doing::Speaking { .. } => pace.speaking,
            Doing::Recovering { .. } | Doing::Changing { .. } => pace.recovering,
            Doing::Guarding => pace.guarding,
            Doing::Ready if sprint && wind > 0 => pace.sprinting,
            Doing::Ready if sprint => pace.spent,
            Doing::Ready => 100,
        };
        pace * seat / 100
    }

    /// Whether the player, or the horse under them, has no breath left to
    /// sprint with.
    pub fn is_spent(&self, fight: &Fight) -> bool {
        self.player_body(fight).is_some_and(|(fighter, _)| {
            let horse = fighter.ridden().map(|horse| horse.fatigue);
            horse.unwrap_or(fighter.fatigue) == 0
        })
    }

    /// `key` has changed what is in their hands, a weapon of this kind if it
    /// is known. Whatever they were in the middle of is off, they let go of
    /// whom they hold, and it takes a moment.
    pub(in crate::combat) fn rearm(&mut self, fight: &Fight, key: ActorKey, kind: Option<&str>) {
        let (Some(fighter), Some(body)) = (fight.fighter(key), self.bodies.get_mut(&key)) else {
            return;
        };
        body.handling = rules().handling(fighter, kind);
        let of = rules().change_weapon;
        body.doing = match body.doing {
            // No quicker way out of what they are still getting over.
            slow @ Doing::Recovering { left, .. } if left > of => slow,
            _ => Doing::Changing { left: of, of },
        };
        (body.pressed, body.held, body.holds) = (0, 0, false);
        if self.player == Some(key) {
            self.grip = None;
        }
    }

    fn player_body<'a>(&'a self, fight: &'a Fight) -> Option<(&'a Combatant, &'a Body)> {
        let key = self.player?;
        let fighter = fight.fighter(key).filter(|f| f.is_up())?;
        Some((fighter, self.bodies.get(&key)?))
    }

    /// Whether everyone still against the party runs and is far enough off
    /// that the player may let them go.
    pub fn may_let_go(&self, fight: &Fight) -> bool {
        let far = i64::from(rules().let_go_at) * CELL;
        let mut foes = fight
            .fighters
            .values()
            .filter(|f| f.is_up() && f.side != Side::PARTY)
            .peekable();
        foes.peek().is_some()
            && foes.all(|foe| {
                fight.ai.broken.contains(&foe.key)
                    && self.nearest_foe(fight, foe).is_none_or(|(_, d)| d >= far)
            })
    }

    /// The player calls off the chase: everyone still running is gone, and
    /// the fight is over. `None` when someone is too near or still fights
    /// ([`Live::may_let_go`]).
    pub fn let_go(&mut self, fight: &mut Fight) -> Option<Vec<CombatEvent>> {
        if !self.may_let_go(fight) {
            return None;
        }
        Some(gone(fight, |side| side != Side::PARTY))
    }

    /// The nearest fighter on their feet of another side, and how far.
    fn nearest_foe(&self, fight: &Fight, me: &Combatant) -> Option<(ActorKey, i64)> {
        let at = self.bodies.get(&me.key)?.at;
        self.bodies
            .iter()
            .filter(|(key, _)| {
                let other = fight.fighter(**key);
                other.is_some_and(|f| f.is_up() && f.side != me.side)
            })
            .map(|(key, body)| (*key, at.distance(body.at)))
            .min_by_key(|&(key, far)| (far, key))
    }

    /// The unaware see the party once it is near, or after a while.
    fn notice(&mut self, fight: &mut Fight) {
        let rules = rules();
        let near = i64::from(rules.noticed_at) * CELL;
        let late = self.tick >= u64::from(rules.unaware_for * TICKS_PER_SECOND);
        let seen = fight.ai.unaware.iter().any(|key| {
            let me = fight.fighter(*key);
            me.is_none_or(|me| self.nearest_foe(fight, me).is_none_or(|(_, d)| d < near))
        });
        if !fight.ai.unaware.is_empty() && (seen || late) {
            self.wake(fight);
        }
    }

    fn wake(&mut self, fight: &mut Fight) {
        fight.ai.unaware.clear();
        self.lose_heart(fight);
    }

    /// Everyone but the party who is afraid enough breaks. The party's own
    /// people stand by the player. A wraith leaves by daylight, whatever its
    /// heart, as it does in a fight by rounds.
    pub(in crate::combat) fn lose_heart(&mut self, fight: &mut Fight) {
        let broke: Vec<ActorKey> = fight
            .fighters
            .values()
            .filter(|f| f.is_up() && f.side != Side::PARTY)
            .filter(|f| !fight.ai.unaware.contains(&f.key) && !fight.ai.broken.contains(&f.key))
            .filter(|f| {
                fight.ai.daylight && f.is_immaterial()
                    || super::planner::breaks(fight, &fight.ai, f, &fight.ai.def_of(f))
            })
            .map(|f| f.key)
            .collect();
        fight.ai.broken.extend(broke);
    }

    /// The end of a round: morale moves, wards run down, and the afraid
    /// break. Whoever runs goes on running; nobody rallies out of sight.
    fn turn(&mut self, fight: &mut Fight, events: &mut Vec<CombatEvent>) {
        let mut turned = Vec::new();
        fight.close_round(&mut turned);
        let ran = fight.ai.broken.clone();
        let unaware = fight.ai.unaware.clone();
        let before = Fight {
            fighters: std::mem::replace(&mut self.began, fight.fighters.clone()),
            ..fight.clone()
        };
        let mut ai = std::mem::take(&mut fight.ai);
        ai.observe(&before, fight, &std::mem::take(&mut self.happened));
        // Someone who was hurt and turned to fight has stopped running.
        let stayed = |key: &ActorKey| ai.profiles.get(key) == before.ai.profiles.get(key);
        let ran: Vec<ActorKey> = ran.into_iter().filter(stayed).collect();
        ai.broken.extend(ran);
        ai.unaware = unaware;
        fight.ai = ai;
        self.lose_heart(fight);
        events.extend(turned);
    }

    /// Whether the party has got away from everyone who still means it harm.
    fn get_away(&mut self, fight: &mut Fight, events: &mut Vec<CombatEvent>) {
        let far = i64::from(rules().lost_at) * CELL;
        let after = fight.fighters.values().filter(|f| {
            f.is_up()
                && f.side != Side::PARTY
                && !fight.ai.broken.contains(&f.key)
                && !fight.ai.unaware.contains(&f.key)
        });
        let mut any = false;
        let behind = after.into_iter().all(|foe| {
            any = true;
            self.nearest_foe(fight, foe).is_none_or(|(_, d)| d >= far)
        });
        self.far = if any && behind { self.far + 1 } else { 0 };
        if self.far >= TICKS_PER_ROUND && fight.outcome.is_none() {
            events.extend(gone(fight, |side| side == Side::PARTY));
        }
    }

    /// The player gets down from their horse, and so does everyone with them,
    /// whatever they were in the middle of. The horses are led out of the fight.
    fn get_down(&mut self, fight: &mut Fight, events: &mut Vec<CombatEvent>) {
        let me = self.player.and_then(|key| fight.fighter(key));
        if !me.is_some_and(|me| me.is_up() && me.ridden().is_some()) {
            return;
        }
        let riders = fight
            .fighters
            .values_mut()
            .filter(|f| f.side == Side::PARTY && f.is_up());
        for rider in riders {
            let Some(horse) = rider.mount.as_mut().filter(|m| m.is_ridden()) else {
                continue;
            };
            horse.state = MountState::Dismounted;
            events.push(CombatEvent::Dismounted { actor: rider.key });
            if let Some(body) = self.bodies.get_mut(&rider.key) {
                let of = rules().get_down;
                body.doing = Doing::Recovering { left: of, of };
            }
        }
    }

    /// Whoever lost the horse under them lies where they fell for a while.
    /// The player only takes as long to get up.
    fn unhorse(&mut self, fight: &Fight, thrown: &BTreeSet<ActorKey>) {
        let of = rules().grapple.lies_for;
        for key in thrown {
            let up = fight.fighter(*key).is_some_and(Combatant::is_up);
            let Some(body) = self.bodies.get_mut(key).filter(|_| up) else {
                continue;
            };
            body.doing = Doing::Recovering { left: of, of };
            if self.player != Some(*key) {
                body.floored = of;
            }
        }
    }

    /// Moves the player to where the hand has walked and starts what it
    /// presses.
    fn take_hand(&mut self, fight: &mut Fight, hand: Option<&Hand>) {
        let (Some(key), Some(hand)) = (self.player, hand) else {
            return;
        };
        let up = fight.fighter(key).is_some_and(Combatant::is_up);
        let Some(body) = self.bodies.get_mut(&key).filter(|_| up) else {
            return;
        };
        body.went = (hand.at.x - body.at.x, hand.at.y - body.at.y);
        body.at = hand.at;
        body.facing = hand.facing;
        body.pressed = if hand.strike {
            REMEMBERED
        } else {
            body.pressed.saturating_sub(1)
        };
        let bow = body.handling.shot.is_some();
        body.holds = bow && hand.hold;
        if bow && hand.guard && matches!(body.doing, Doing::Winding { .. }) {
            // They lower it again.
            body.doing = Doing::Ready;
            body.pressed = 0;
        }
        if self.grip.is_some() {
            // Both hands are full ([`Live::wrestle`]).
            (body.doing, body.pressed) = (Doing::Ready, 0);
            return;
        }
        if matches!(body.doing, Doing::Ready | Doing::Guarding) {
            body.held = 0;
            let says = hand.speak.filter(|words| fight.may_speak(key, *words));
            body.doing = if let Some(what) = says {
                let of = what.ticks();
                Doing::Speaking { left: of, of, what }
            } else if hand.grab && fight.fighters[&key].ridden().is_none() {
                let of = rules().grapple.wind;
                Doing::Grabbing { left: of, of }
            } else if body.pressed > 0 && !(bow && hand.guard) {
                body.pressed = 0;
                let of = body.handling.wind;
                Doing::Winding { left: of, of }
            } else if hand.guard && body.handling.shot.is_none() {
                Doing::Guarding
            } else {
                Doing::Ready
            };
        }
        let sprints = hand.sprint && body.went != (0, 0) && body.doing == Doing::Ready;
        if sprints && self.tick.is_multiple_of(u64::from(rules().sprint_ticks)) {
            let fighter = fight.fighters.get_mut(&key).expect("checked");
            let horse = fighter.mount.as_mut().filter(|m| m.is_ridden());
            let tires = horse.map_or(&mut fighter.fatigue, |horse| &mut horse.fatigue);
            *tires = tires.saturating_sub(1);
        }
        // Nobody holds a drawn bow for long.
        if body.holds && matches!(body.doing, Doing::Winding { left: 1, .. }) {
            body.held += 1;
            let fighter = fight.fighters.get_mut(&key).expect("checked");
            if body.held.is_multiple_of(rules().hold_ticks) {
                fighter.fatigue = fighter.fatigue.saturating_sub(1);
            }
            body.holds = fighter.fatigue > 0;
        }
    }

    /// Does what someone's own mind has settled on.
    fn act(&mut self, fight: &Fight, ground: &dyn Footing, key: ActorKey, act: Act) {
        let fighter = &fight.fighters[&key];
        let body = self.bodies.get_mut(&key).expect("a body that acts");
        body.mind = act.mind;
        if let Some(facing) = act.facing {
            body.facing = facing;
        }
        if matches!(body.doing, Doing::Ready | Doing::Guarding) {
            body.doing = if let Some(what) = act.says {
                let of = what.ticks();
                Doing::Speaking { left: of, of, what }
            } else if act.strike {
                let of = body.handling.wind * rules().warning / 100;
                Doing::Winding { left: of, of }
            } else if act.guard {
                Doing::Guarding
            } else {
                Doing::Ready
            };
        }
        body.went = (0, 0);
        if let Some((way, pace)) = act.go {
            let slowed = match body.doing {
                Doing::Winding { .. } | Doing::Grabbing { .. } => rules().pace.winding,
                Doing::Speaking { .. } => rules().pace.speaking,
                Doing::Guarding => rules().pace.guarding,
                Doing::Recovering { .. } | Doing::Changing { .. } => rules().pace.recovering,
                Doing::Ready => 100,
            };
            let pace = i64::from(pace * slowed / 100);
            let step = WALK * i64::from(fighter.speed()) * pace / 1600;
            let to = body.at.along(way, step.min(CELL - 1));
            let to = slide(ground, body.at, to.x - body.at.x, to.y - body.at.y);
            body.went = (to.x - body.at.x, to.y - body.at.y);
            body.at = to;
        }
    }

    /// Pushes apart bodies that stand in each other. The player is never
    /// pushed: the others give way.
    fn make_room(&mut self, fight: &Fight, ground: &dyn Footing) {
        let up: Vec<ActorKey> = self
            .bodies
            .keys()
            .filter(|key| fight.fighter(**key).is_some_and(Combatant::is_up))
            .copied()
            .collect();
        for (i, &a) in up.iter().enumerate() {
            for &b in &up[i + 1..] {
                let (at, to) = (self.bodies[&a].at, self.bodies[&b].at);
                let room = radius(&fight.fighters[&a]) + radius(&fight.fighters[&b]);
                let over = room - at.distance(to);
                if over <= 0 {
                    continue;
                }
                let way = Way::between(at, to).unwrap_or(Way::EAST);
                for (key, sign) in [(a, -1), (b, 1)] {
                    if Some(key) == self.player {
                        continue;
                    }
                    let with_player = Some(a) == self.player || Some(b) == self.player;
                    let push = if with_player { over } else { over / 2 + 1 }.min(CELL / 4);
                    let body = self.bodies.get_mut(&key).expect("up");
                    let pushed = body.at.along(way, sign * push);
                    body.at = slide(ground, body.at, pushed.x - body.at.x, pushed.y - body.at.y);
                }
            }
        }
    }

    /// Runs every windup on a tick. What lands strikes whoever is there, and
    /// arrows fly on.
    fn strike(
        &mut self,
        fight: &mut Fight,
        ground: &dyn Footing,
        events: &mut Vec<CombatEvent>,
    ) -> Blows {
        let mut blows = Blows::default();
        let mut landing = Vec::new();
        let mut grasps = false;
        let mut said = Vec::new();
        for (&key, body) in &mut self.bodies {
            if !fight.fighter(key).is_some_and(Combatant::is_up) {
                body.doing = Doing::Ready;
                continue;
            }
            body.doing = match body.doing {
                held @ Doing::Winding { left: 1, .. } if body.holds => held,
                Doing::Winding { left, .. } if left <= 1 => {
                    landing.push(key);
                    let of = body.handling.recover;
                    Doing::Recovering { left: of, of }
                }
                Doing::Winding { left, of } => Doing::Winding { left: left - 1, of },
                Doing::Grabbing { left, .. } if left <= 1 => {
                    grasps = true;
                    let of = rules().grapple.wind;
                    Doing::Recovering { left: of, of }
                }
                Doing::Grabbing { left, of } => Doing::Grabbing { left: left - 1, of },
                Doing::Speaking { left, what, .. } if left <= 1 => {
                    said.push((key, what));
                    Doing::Ready
                }
                Doing::Speaking { left, of, what } => Doing::Speaking {
                    left: left - 1,
                    of,
                    what,
                },
                Doing::Recovering { left, .. } | Doing::Changing { left, .. } if left <= 1 => {
                    Doing::Ready
                }
                Doing::Changing { left, of } => Doing::Changing { left: left - 1, of },
                Doing::Recovering { left, of } => Doing::Recovering { left: left - 1, of },
                other => other,
            };
        }
        if grasps {
            self.grasp(fight, events);
        }
        for words in said {
            self.spoken(fight, words, &mut blows, events);
        }
        self.fly(fight, ground, &mut blows, events);
        for key in landing {
            let body = &self.bodies[&key];
            if let Some(speed) = body.handling.shot {
                self.arrows.push(Arrow {
                    by: key,
                    at: body.at,
                    way: body.facing,
                    speed: i64::from(speed) * CELL / 100,
                    left: body.handling.reach(),
                    passed: BTreeSet::new(),
                });
                continue;
            }
            for (i, target) in self.in_reach(fight, key).into_iter().enumerate() {
                self.hit(fight, key, target, i as u64, &mut blows, events);
            }
        }
        blows
    }

    /// Whoever `key` would strike as they stand and look, the nearest first,
    /// as many as the weapon can. A blade never strikes its own side.
    fn in_reach(&self, fight: &Fight, key: ActorKey) -> Vec<ActorKey> {
        let me = &fight.fighters[&key];
        let body = &self.bodies[&key];
        let mut found: Vec<(i64, ActorKey)> = self
            .bodies
            .iter()
            .filter_map(|(&other, there)| {
                let them = fight.fighter(other)?;
                if them.side == me.side || !them.is_up() {
                    return None;
                }
                let far = body.at.distance(there.at) - radius(me) - radius(them);
                // Someone this close fills the view: anywhere in front will do.
                let arc = if far < CELL / 8 {
                    90
                } else {
                    body.handling.arc
                };
                let faced =
                    Way::between(body.at, there.at).is_none_or(|way| body.facing.covers(way, arc));
                (far <= body.handling.reach() && faced).then_some((far, other))
            })
            .collect();
        found.sort_unstable();
        let most = body.handling.most;
        found.into_iter().take(most).map(|(_, key)| key).collect()
    }

    /// Whom the player would strike if a blow of theirs landed now, or an
    /// arrow flew: the nearest first. What stands between is not looked at.
    pub fn in_the_way(&self, fight: &Fight) -> Vec<ActorKey> {
        let free = self.player_body(fight).filter(|_| self.grip.is_none());
        let Some((me, body)) = free else {
            return Vec::new();
        };
        if body.handling.shot.is_none() {
            let mut found = self.in_reach(fight, me.key);
            found.retain(|key| me.can_harm(&fight.fighters[key]));
            return found;
        }
        let mut found: Vec<(i64, ActorKey)> = self
            .bodies
            .iter()
            .filter_map(|(&key, there)| {
                let them = fight
                    .fighter(key)
                    .filter(|f| f.is_up() && f.key != me.key && me.can_harm(f))?;
                let far = body.at.distance(there.at);
                // Where the arrow is when it is as far off as they are.
                let past = body.at.along(body.facing, far);
                let hit = past.distance(there.at) <= radius(them) + ARROW;
                (hit && far <= body.handling.reach()).then_some((far, key))
            })
            .collect();
        found.sort_unstable();
        found.into_iter().take(1).map(|(_, key)| key).collect()
    }

    /// Moves every arrow on, up to the first body or wall in its way.
    fn fly(
        &mut self,
        fight: &mut Fight,
        ground: &dyn Footing,
        blows: &mut Blows,
        events: &mut Vec<CombatEvent>,
    ) {
        let mut arrows = std::mem::take(&mut self.arrows);
        arrows.retain_mut(|arrow| {
            let parts = (arrow.speed / (CELL / 4)).max(1);
            for _ in 0..parts {
                arrow.at = arrow.at.along(arrow.way, arrow.speed / parts);
                arrow.left -= arrow.speed / parts;
                if arrow.left <= 0 || solid(ground, arrow.at.cell()) {
                    return false;
                }
                let struck = self.bodies.iter().find(|(key, body)| {
                    let them = fight.fighter(**key).filter(|f| f.is_up());
                    **key != arrow.by
                        && !arrow.passed.contains(*key)
                        && them.is_some_and(|f| body.at.distance(arrow.at) <= radius(f) + ARROW)
                });
                if let Some((&target, _)) = struck {
                    if self.hit(fight, arrow.by, target, 0, blows, events) {
                        return false;
                    }
                    arrow.passed.insert(target);
                }
            }
            true
        });
        self.arrows.extend(arrows);
    }

    /// A blow of `attacker`'s, the `nth` of the tick, reaches `target`.
    /// Whether it struck home.
    fn hit(
        &self,
        fight: &mut Fight,
        attacker: ActorKey,
        target: ActorKey,
        nth: u64,
        blows: &mut Blows,
        events: &mut Vec<CombatEvent>,
    ) -> bool {
        let (a, t) = (&fight.fighters[&attacker], &fight.fighters[&target]);
        let whiff = if !a.may_strike(target) {
            Some(WhiffReason::Bound)
        } else if !a.can_harm(t) {
            Some(WhiffReason::PassedThrough)
        } else {
            None
        };
        if let Some(reason) = whiff {
            events.push(CombatEvent::StrikeWhiffed {
                attacker,
                target,
                reason,
            });
            return false;
        }
        let there = &self.bodies[&target];
        let from = Way::between(there.at, self.bodies[&attacker].at);
        // A guard covers the front half.
        let guarded =
            there.doing == Doing::Guarding && from.is_none_or(|way| there.facing.covers(way, 80));
        let mut clean = strike_chance(a, t, guarded);
        if self.is_helpless(target) {
            clean = (clean + rules().grapple.helpless).min(100);
        }
        let draw = fight.draw(self.moment(), attacker, Purpose::Hit, nth);
        let contact: Option<Contact> = rules().blows.contact(draw, clean, guarded);
        fight.deal(
            (self.moment(), nth),
            attacker,
            target,
            contact,
            blows,
            events,
        );
        contact.is_some()
    }

    /// What being struck does to the mind: the unaware wake, those who run
    /// may give up, and nobody forgets who hurt them.
    fn after_blows(&mut self, fight: &mut Fight, blows: &Blows, events: &mut Vec<CombatEvent>) {
        if blows.attacked.is_empty() {
            return;
        }
        let mut hurt = Vec::new();
        for event in events.iter() {
            if let CombatEvent::AttackResolved {
                attacker,
                target,
                damage,
                ..
            } = event
            {
                if let Some(body) = self.bodies.get_mut(target) {
                    body.mind.struck_by(*attacker);
                }
                if *damage > 0 {
                    hurt.push((*target, *attacker));
                }
            }
        }
        if !fight.ai.unaware.is_empty() {
            self.wake(fight);
        }
        self.shaken(fight, events);
        // An animal that ran turns on the one who hurt it there and then,
        // not when the round is over.
        for (key, by) in hurt {
            let Some(me) = fight.fighter(key).filter(|f| f.is_up()).cloned() else {
                continue;
            };
            if fight.ai.provoke(&me) {
                if let Some(body) = self.bodies.get_mut(&key) {
                    body.mind.turn_on(by);
                }
            }
        }
        for &key in &blows.attacked {
            let Some(me) = fight.fighter(key).filter(|f| f.is_up()) else {
                continue;
            };
            let profile = fight.ai.profile(me);
            let animal = fight.ai.def(profile.archetype).animal;
            if !fight.ai.broken.contains(&key) || animal || !profile.yields {
                continue;
            }
            let willing = fight.ai.difficulty.yield_willingness_pct;
            let draw = fight.draw(self.moment(), key, Purpose::Ai, D_GIVE_UP);
            if !roll_chance(draw, willing) {
                continue;
            }
            self.give_up(fight, key, events);
        }
    }

    /// `key` offers to give up, and every side it fights takes it or not.
    fn give_up(&self, fight: &mut Fight, key: ActorKey, events: &mut Vec<CombatEvent>) {
        let side = fight.fighters[&key].side;
        let sides: BTreeSet<Side> = fight
            .fighters
            .values()
            .filter(|f| f.is_up() && f.side != side)
            .map(|f| f.side)
            .collect();
        let refused = sides
            .into_iter()
            .find(|by| !accepts_yield(fight, *by, key, self.moment()));
        if let Some(by) = refused {
            events.push(CombatEvent::YieldRefused { actor: key, by });
        } else {
            let me = fight.fighters.get_mut(&key).expect("who gives up");
            me.standing = Standing::Yielded;
            events.push(CombatEvent::Yielded { actor: key });
        }
    }

    /// Writes where everyone stands into the fight's own cells, counted from
    /// the ground cell under its first.
    pub(super) fn place(&self, fight: &mut Fight) {
        let Some(origin) = fight.grid.origin else {
            return;
        };
        for (key, body) in &self.bodies {
            if let Some(fighter) = fight.fighters.get_mut(key) {
                let cell = body.at.cell();
                fighter.cell = Cell::new(cell.x - origin.x, cell.y - origin.y);
            }
        }
    }
}

/// Takes everyone on their feet of the sides `whose` picks out of the fight,
/// which is over if that leaves one side.
fn gone(fight: &mut Fight, whose: impl Fn(Side) -> bool) -> Vec<CombatEvent> {
    let mut events = Vec::new();
    for fighter in fight.fighters.values_mut() {
        if fighter.is_up() && whose(fighter.side) {
            fighter.standing = Standing::Fled;
            events.push(CombatEvent::Fled { actor: fighter.key });
        }
    }
    if let Some(outcome) = fight.check_outcome() {
        fight.outcome = Some(outcome);
        events.push(CombatEvent::FightOver { outcome });
    }
    events
}
