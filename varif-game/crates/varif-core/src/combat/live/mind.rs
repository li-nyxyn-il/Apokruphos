//! What everyone the player does not control does with a tick.
//!
//! Each reads the fight as the tick found it, so nothing depends on who is
//! asked first. A mind keeps to one target while it can, comes at it round
//! whatever stands between, strikes when it has it in reach and waits a
//! little between blows. No more than a few press one target; the others
//! circle. Whoever breaks runs until nobody is near, and turns to fight only
//! where there is nowhere to run.

use super::super::planner::health_band;
use super::ground::{heading, walks_straight};
use super::*;
use crate::combat::{Archetype, ArchetypeDef, BreakResponse, Focus};
use crate::rng::roll_range;

/// Ticks between two looks around, for a target or for the way.
const LOOK_EVERY: u32 = 8;
/// How much nearer than it is the one already fought counts, and the one who
/// struck last.
const LOYALTY: i64 = 2 * CELL;
/// The same for whoever struck last an animal that turned on being hurt: it
/// goes past others to get at them.
const GRUDGE: i64 = 12 * CELL;
/// How much nearer each quarter of lost health makes someone, to those who
/// go for the weakest.
const WEAKNESS: i64 = 3 * CELL;
/// How far from the player their people go after someone who runs.
const CHASE: i64 = 12 * CELL;
/// How near the player their people stay when there is nobody to fight.
const COMPANY: i64 = 3 * CELL;
/// Where those who circle keep to, past their bodies.
const RING: i64 = 2 * CELL + CELL / 2;
/// Nearer than this an archer backs away, and farther than that it comes on.
const TOO_NEAR: i64 = 5 * CELL;
const SHOT: i64 = 24 * CELL;
/// A spirit nearer than this has those who cannot harm it raise a ward.
const WARDED_FROM: i64 = 6 * CELL;
/// Cells of a fighter's leash on open ground, for one on a scene's.
const LEASH: i64 = 4;

/// What one keeps in mind from tick to tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mind {
    target: Option<ActorKey>,
    /// Who struck it last.
    hurt_by: Option<ActorKey>,
    /// Ticks before it strikes again.
    rest: u32,
    /// Ticks before it looks around again.
    look: u32,
    /// Where it heads on its way round something.
    way_round: Option<Spot>,
    /// The way it runs.
    run: Option<Way>,
    /// Whose blow it sees coming, and whether it guards against it.
    sees: Option<ActorKey>,
    guards: bool,
}

impl Mind {
    pub(super) fn struck_by(&mut self, by: ActorKey) {
        self.hurt_by = Some(by);
    }

    /// Turns on `by` at once, whatever it was about.
    pub(super) fn turn_on(&mut self, by: ActorKey) {
        self.target = Some(by);
        self.run = None;
        self.way_round = None;
        self.look = LOOK_EVERY;
        self.rest = 0;
    }
}

/// What a mind has settled on for the tick.
#[derive(Clone, Copy, Debug)]
pub(super) struct Act {
    pub mind: Mind,
    pub facing: Option<Way>,
    pub strike: bool,
    pub guard: bool,
    pub gives_up: bool,
    pub says: Option<Words>,
    /// Which way it goes, and how fast out of 100.
    pub go: Option<(Way, u32)>,
}

impl Act {
    fn still(mind: Mind) -> Act {
        Act {
            mind,
            facing: None,
            strike: false,
            guard: false,
            gives_up: false,
            says: None,
            go: None,
        }
    }
}

/// One fighter as it makes up its mind.
struct Thinker<'a> {
    live: &'a Live,
    fight: &'a Fight,
    ground: &'a dyn Footing,
    me: &'a Combatant,
    body: &'a Body,
    def: ArchetypeDef,
}

impl Live {
    /// What everyone but the player does this tick.
    pub(super) fn decide(&self, fight: &Fight, ground: &dyn Footing) -> Vec<(ActorKey, Act)> {
        self.bodies
            .iter()
            .filter(|(key, _)| Some(**key) != self.player && !self.is_helpless(**key))
            .filter_map(|(&key, body)| {
                let me = fight.fighter(key).filter(|f| f.is_up())?;
                let def = fight.ai.def_of(me);
                let thinker = Thinker {
                    live: self,
                    fight,
                    ground,
                    me,
                    body,
                    def,
                };
                Some((key, thinker.think()))
            })
            .collect()
    }
}

impl Thinker<'_> {
    fn think(&self) -> Act {
        let mut mind = self.body.mind;
        if self.fight.ai.unaware.contains(&self.me.key) {
            return Act::still(mind);
        }
        mind.look = mind.look.saturating_sub(1);
        if matches!(self.body.doing, Doing::Ready | Doing::Guarding) {
            mind.rest = mind.rest.saturating_sub(1);
        }
        if let Doing::Speaking { what, .. } = self.body.doing {
            return self.speaking(mind, what);
        }
        // A spirit held by its name cannot leave.
        if self.fight.ai.broken.contains(&self.me.key) && self.me.bound.is_none() {
            match self.def.on_break {
                BreakResponse::Flee | BreakResponse::Withdraw => {
                    if let Some(act) = self.run(mind) {
                        return act;
                    }
                    // Nowhere to run: it turns and fights.
                }
                BreakResponse::Freeze => return self.stand_guard(mind),
                BreakResponse::Yield => {
                    return Act {
                        gives_up: mind.look == 0,
                        mind: Mind {
                            look: if mind.look == 0 {
                                TICKS_PER_SECOND
                            } else {
                                mind.look
                            },
                            ..mind
                        },
                        ..Act::still(mind)
                    }
                }
            }
        }
        if let Some(act) = self.rite(&mut mind) {
            return act;
        }
        let gone = |key| self.there(key).is_none();
        if mind.look == 0 || mind.target.is_none_or(gone) {
            mind.target = self.pick_target(&mind);
        }
        match mind.target.and_then(|key| Some((key, self.there(key)?))) {
            Some((key, them)) => self.fight(mind, key, them),
            None => Act {
                says: self.needs_a_ward().then_some(Words::Ward),
                ..self.wait(mind)
            },
        }
    }

    /// In the middle of `words`: it looks at whom they are for, and keeps
    /// within hearing of them.
    fn speaking(&self, mut mind: Mind, words: Words) -> Act {
        let to = match words {
            Words::Ward => None,
            Words::Name(key) | Words::Rite(key) => self.there(key),
        };
        let go = to
            .filter(|(them, body)| self.gap(them, body) > words.carry() * 3 / 4)
            .and_then(|(_, body)| self.go_to(&mut mind, body.at));
        Act {
            facing: to.and_then(|(_, body)| Way::between(self.body.at, body.at)),
            go,
            ..Act::still(mind)
        }
    }

    /// The rite it speaks, or its way to where the spirit will hear it. Only
    /// for one who knows the litany.
    fn rite(&self, mind: &mut Mind) -> Option<Act> {
        if !self.me.rites.litany || !matches!(self.body.doing, Doing::Ready | Doing::Guarding) {
            return None;
        }
        let spoken_to = self.live.bodies.keys().filter_map(|&key| {
            let words = self.live.says(key)?;
            match words {
                Words::Rite(spirit) => Some(spirit),
                _ => None,
            }
        });
        let kept = self.ground_kept();
        let far = |key| {
            let (them, body) = self.there(key)?;
            let near = |(middle, far): (Spot, i64)| middle.distance(body.at) <= far;
            let gap = self.gap(them, body);
            let heard = gap <= Words::Rite(key).carry();
            (heard || kept.is_none_or(near)).then_some(gap)
        };
        let spirit = self
            .fight
            .rite_to_speak(self.me, &spoken_to.collect(), far)?;
        let words = Words::Rite(spirit);
        let (_, body) = self.there(spirit)?;
        let near = far(spirit)? <= words.carry() * 3 / 4;
        Some(Act {
            facing: Way::between(self.body.at, body.at),
            says: near.then_some(words),
            go: if near {
                None
            } else {
                self.go_to(mind, body.at)
            },
            ..Act::still(*mind)
        })
    }

    /// Whether a spirit is near one who can do nothing to it and has no ward.
    fn needs_a_ward(&self) -> bool {
        let near = |(them, body): (&Combatant, &Body)| {
            let foe = them.side != self.me.side && them.spirit.is_some();
            foe && self.gap(them, body) < WARDED_FROM
        };
        self.me.spirit.is_none() && self.me.ward == 0 && self.others().any(near)
    }

    /// Another fighter's body, while they are on their feet.
    fn there(&self, key: ActorKey) -> Option<(&Combatant, &Body)> {
        let them = self.fight.fighter(key).filter(|f| f.is_up())?;
        Some((them, self.live.bodies.get(&key)?))
    }

    fn others(&self) -> impl Iterator<Item = (&Combatant, &Body)> {
        self.live.bodies.keys().filter_map(|&key| self.there(key))
    }

    /// How far a body is, past both bodies.
    fn gap(&self, them: &Combatant, body: &Body) -> i64 {
        self.body.at.distance(body.at) - radius(self.me) - radius(them)
    }

    fn ours(&self) -> bool {
        self.me.side == Side::PARTY
    }

    fn style(&self) -> Style {
        self.body.orders.style
    }

    /// Where the player stands, while they are on their feet.
    fn player_at(&self) -> Option<Spot> {
        self.live.player_body(self.fight).map(|(_, body)| body.at)
    }

    /// The ground it keeps to, by its middle and how far round it: that of
    /// its post, or what the player's people have been told ([`Style`]).
    fn ground_kept(&self) -> Option<(Spot, i64)> {
        if !self.ours() {
            let leash = i64::from(self.def.leash?) * LEASH * CELL;
            return Some((self.body.home, leash));
        }
        let keeps = &rules().keeps;
        match self.style() {
            _ if self.body.orders.strike.is_some() => None,
            Style::Press => None,
            Style::Close => Some((self.player_at()?, i64::from(keeps.close) * CELL)),
            Style::Hold => Some((self.body.home, i64::from(keeps.hold) * CELL)),
            Style::Back => Some((self.body.at, 2 * CELL)),
        }
    }

    /// Where it stands with nobody to fight, and how near that will do.
    fn stands(&self) -> Option<(Spot, i64)> {
        if !self.ours() {
            return Some((self.ground_kept()?.0, CELL / 2));
        }
        let player = self.player_at();
        match self.style() {
            Style::Press | Style::Close => Some((player?, COMPANY)),
            Style::Hold => Some((self.body.home, CELL / 2)),
            Style::Back => {
                let player = player?;
                let foe = self.live.nearest_foe(self.fight, self.me)?.0;
                let away = Way::between(self.live.bodies.get(&foe)?.at, player)?;
                let back = i64::from(rules().keeps.back) * CELL;
                Some((player.along(away, back), CELL))
            }
        }
    }

    /// Whom to go for: the nearest or the weakest, by what the fighter is
    /// like, with some loyalty to the one it is at already.
    fn pick_target(&self, mind: &Mind) -> Option<ActorKey> {
        let told = self.body.orders.strike;
        if let Some((them, _)) = told.and_then(|key| self.there(key)) {
            if self.me.may_strike(them.key) && self.me.can_harm(them) {
                return told;
            }
        }
        let lead = self.player_at();
        let ours = self.ours();
        let kept = self.ground_kept();
        // An arrow goes farther than the one who shoots it.
        let shoots = ours && self.body.handling.shot.is_some();
        let grudge = match self.fight.ai.profile(self.me).archetype {
            Archetype::Provoked => GRUDGE,
            _ => LOYALTY,
        };
        self.others()
            .filter(|(them, _)| {
                them.side != self.me.side && self.me.may_strike(them.key) && self.me.can_harm(them)
            })
            .filter(|(them, body)| {
                // The player's people leave those who run to the player,
                // unless they are near.
                let runs = self.fight.ai.broken.contains(&them.key);
                !(ours && runs) || lead.is_none_or(|at| at.distance(body.at) <= CHASE)
            })
            .filter(|(_, body)| {
                shoots || kept.is_none_or(|(middle, far)| middle.distance(body.at) <= far)
            })
            .min_by_key(|(them, body)| {
                let mut far = self.body.at.distance(body.at);
                if self.def.focus == Focus::Weakest {
                    far += i64::from(health_band(them)) * WEAKNESS;
                }
                if mind.target == Some(them.key) {
                    far -= LOYALTY;
                }
                if mind.hurt_by == Some(them.key) {
                    far -= grudge;
                }
                (far, them.key)
            })
            .map(|(them, _)| them.key)
    }

    /// Nobody to fight: each goes where they stand then ([`Thinker::stands`]).
    fn wait(&self, mut mind: Mind) -> Act {
        let go = self
            .stands()
            .filter(|(to, near)| to.distance(self.body.at) > *near)
            .and_then(|(to, _)| self.go_to(&mut mind, to));
        Act {
            facing: go.map(|(way, _)| way),
            go,
            ..Act::still(mind)
        }
    }

    /// Which way to go to get to `to`, round whatever is in between.
    fn go_to(&self, mind: &mut Mind, to: Spot) -> Option<(Way, u32)> {
        let there = |spot: Spot| spot.distance(self.body.at) < CELL / 4;
        if mind.look == 0 || mind.way_round.is_some_and(there) {
            let towards = heading(self.ground, self.body.at, to);
            mind.way_round = (towards != to).then_some(towards);
            mind.look = LOOK_EVERY;
        }
        let towards = mind.way_round.unwrap_or(to);
        let way = Way::between(self.body.at, towards)?;
        Some((self.past_friends(way, towards), 100))
    }

    /// `way`, or round whoever of its own side stands right in it: the player
    /// gives way to nobody.
    fn past_friends(&self, way: Way, to: Spot) -> Way {
        let ahead = self.others().filter_map(|(them, there)| {
            let friend = them.side == self.me.side && them.key != self.me.key;
            let near = friend && self.gap(them, there) < CELL / 4;
            let at_them = Way::between(self.body.at, there.at)?;
            let before = there.at.distance(self.body.at) < to.distance(self.body.at);
            (near && before && way.covers(at_them, 50)).then_some(at_them)
        });
        let Some(them) = ahead.into_iter().next() else {
            return way;
        };
        // They are to its left when this is negative.
        let side = i64::from(way.x) * i64::from(them.y) - i64::from(way.y) * i64::from(them.x);
        way.turned(if side > 0 { 6 } else { 2 })
    }

    fn stand_guard(&self, mind: Mind) -> Act {
        let nearest = self.live.nearest_foe(self.fight, self.me);
        let facing =
            nearest.and_then(|(key, _)| Way::between(self.body.at, self.live.bodies.get(&key)?.at));
        Act {
            facing,
            guard: true,
            ..Act::still(mind)
        }
    }

    fn fight(&self, mut mind: Mind, key: ActorKey, (them, there): (&Combatant, &Body)) -> Act {
        let gap = self.gap(them, there);
        let towards = Way::between(self.body.at, there.at);
        if self.body.handling.shot.is_some() {
            return self.shoot(mind, them, there, gap);
        }
        let reach = self.body.handling.reach();
        // It turns with them through the first half of the windup. After that
        // the blow is committed to where it was aimed, and may be stepped out
        // of.
        if let Doing::Winding { left, of } = self.body.doing {
            let facing = towards.filter(|_| left * 2 > of);
            let ahead = facing.unwrap_or(self.body.facing);
            return Act {
                facing,
                go: (gap > reach / 2).then_some((ahead, 100)),
                ..Act::still(mind)
            };
        }
        self.watch(&mut mind);
        if mind.guards {
            return Act {
                facing: mind
                    .sees
                    .and_then(|by| Way::between(self.body.at, self.live.bodies.get(&by)?.at))
                    .or(towards),
                guard: true,
                ..Act::still(mind)
            };
        }
        let facing = towards;
        let (keep, pressing) = if self.crowded(key, them, gap) {
            (RING, false)
        } else {
            (reach * 7 / 10, true)
        };
        if pressing && mind.rest == 0 && gap <= reach * 85 / 100 {
            mind.rest = self.rest();
            return Act {
                facing,
                strike: true,
                ..Act::still(mind)
            };
        }
        let go = if gap > keep {
            self.go_to(&mut mind, there.at)
        } else {
            // Sideways, each to their own hand.
            let side = if self.me.key.0.is_multiple_of(2) {
                2
            } else {
                6
            };
            // With the longer weapon it gives ground to keep them at its end.
            let longer = reach > self.live.bodies[&key].handling.reach();
            let back = gap < if longer { keep * 2 / 3 } else { keep / 3 };
            towards.map(|way| (way.turned(if back { 4 } else { side }), 40))
        };
        Act {
            facing,
            go,
            ..Act::still(mind)
        }
    }

    /// Whether enough others are already at the one it goes for.
    fn crowded(&self, target: ActorKey, them: &Combatant, gap: i64) -> bool {
        if self.body.orders.strike == Some(target) {
            return false;
        }
        let at_them = self
            .others()
            .filter(|(other, body)| {
                other.side == self.me.side
                    && other.key != self.me.key
                    && Some(other.key) != self.live.player
                    && body.handling.shot.is_none()
                    && body.mind.target == Some(target)
                    && !self.fight.ai.broken.contains(&other.key)
            })
            .filter(|(other, body)| {
                let theirs =
                    body.at.distance(self.live.bodies[&target].at) - radius(other) - radius(them);
                (theirs, other.key) < (gap, self.me.key)
            })
            .count();
        at_them >= rules().press + usize::from(them.size.saturating_sub(1))
    }

    fn rest(&self) -> u32 {
        let (least, most) = rules().rest;
        let draw = self
            .fight
            .draw(self.live.moment(), self.me.key, Purpose::Ai, D_REST);
        roll_range(draw, least, most)
    }

    /// Looks out for a blow on its way, and makes up its mind once whether to
    /// guard against it. Animals do not.
    fn watch(&self, mind: &mut Mind) {
        let coming = self.others().find(|(them, body)| {
            let near = self.gap(them, body) <= body.handling.reach() + CELL / 4;
            let winding = matches!(body.doing, Doing::Winding { .. });
            let at_me = Way::between(body.at, self.body.at)
                .is_none_or(|way| body.facing.covers(way, body.handling.arc));
            them.side != self.me.side && winding && near && at_me
        });
        let seen = coming.map(|(them, _)| them.key);
        if seen != mind.sees {
            mind.sees = seen;
            let draw = self
                .fight
                .draw(self.live.moment(), self.me.key, Purpose::Ai, D_GUARD);
            mind.guards = seen.is_some() && !self.def.animal && roll_chance(draw, rules().guards);
        }
    }

    /// An archer keeps off, and shoots when nothing and nobody of its own
    /// side is in the way.
    fn shoot(&self, mut mind: Mind, them: &Combatant, there: &Body, gap: i64) -> Act {
        let speed = self.body.handling.shot.map_or(1, i64::from) * CELL / 100;
        // Aimed at where they will be when it gets there.
        let flight = gap.max(0) / speed.max(1);
        let ahead = Spot {
            x: there.at.x + there.went.0 * flight,
            y: there.at.y + there.went.1 * flight,
        };
        let aim = Way::between(self.body.at, ahead);
        let clear = gap <= SHOT && self.clear_shot(them, there);
        let drawing = matches!(self.body.doing, Doing::Winding { .. });
        let towards = Way::between(self.body.at, there.at);
        let mut act = Act {
            facing: aim,
            ..Act::still(mind)
        };
        if drawing {
            return act;
        }
        let kept = self.ground_kept().filter(|_| self.ours());
        let strays = |at: Spot| kept.is_some_and(|(middle, far)| middle.distance(at) > far);
        let near = if self.ours() && self.style() == Style::Back {
            i64::from(rules().keeps.back) * CELL
        } else {
            TOO_NEAR
        };
        if let (true, Some((middle, _))) = (strays(self.body.at), kept) {
            act.go = self.go_to(&mut mind, middle);
            act.mind = mind;
        } else if clear && mind.rest == 0 {
            act.mind.rest = self.rest();
            act.strike = true;
        } else if gap < near {
            // Straight back, or to a side where the back is to a wall.
            act.go = towards.and_then(|way| {
                [4, 3, 5, 2, 6]
                    .into_iter()
                    .map(|turn| way.turned(turn))
                    .find(|&way| self.open(way, CELL))
                    .map(|way| (way, 100))
            });
        } else if !clear {
            act.go = self.go_to(&mut mind, there.at);
            act.mind = mind;
        }
        // Not off the ground they keep, unless on the way back to it.
        let off = |(way, _): &(Way, u32)| strays(self.body.at.along(*way, CELL / 4));
        if !strays(self.body.at) {
            act.go = act.go.filter(|go| !off(go));
        }
        act
    }

    /// Whether the ground is open for `far` along `way`.
    fn open(&self, way: Way, far: i64) -> bool {
        walks_straight(self.ground, self.body.at, self.body.at.along(way, far))
    }

    fn clear_shot(&self, them: &Combatant, there: &Body) -> bool {
        let far = self.body.at.distance(there.at);
        let Some(way) = Way::between(self.body.at, there.at) else {
            return true;
        };
        let in_the_way = self.others().any(|(other, body)| {
            let (x, y) = (body.at.x - self.body.at.x, body.at.y - self.body.at.y);
            let (wx, wy) = (i64::from(way.x), i64::from(way.y));
            let along = (x * wx + y * wy) / CELL;
            let aside = (x * wy - y * wx).abs() / CELL;
            other.side == self.me.side
                && other.key != self.me.key
                && other.key != them.key
                && (0..far).contains(&along)
                && aside < radius(other) + ARROW + CELL / 8
        });
        !in_the_way && sees(self.ground, self.body.at, there.at)
    }

    /// Away from everyone near, the way that is open, until there is ground
    /// enough between them. There it stands and looks back, and runs again
    /// when they come near enough. `None` with nowhere to go.
    fn run(&self, mut mind: Mind) -> Option<Act> {
        let far = i64::from(rules().run_for) * CELL;
        let (them, nearest) = self.live.nearest_foe(self.fight, self.me)?;
        let stands = mind.run.is_none() && nearest >= i64::from(rules().let_go_at) * CELL;
        if nearest >= far || stands {
            mind.run = None;
            let back = self.live.bodies.get(&them);
            return Some(Act {
                facing: back.and_then(|them| Way::between(self.body.at, them.at)),
                ..Act::still(mind)
            });
        }
        if mind.look == 0 || mind.run.is_none() {
            let mut away = (0, 0);
            for (_, body) in self.others().filter(|(them, _)| them.side != self.me.side) {
                let distance = self.body.at.distance(body.at).max(1);
                let Some(way) = Way::between(body.at, self.body.at) else {
                    continue;
                };
                // The nearer someone is, the more they count.
                let weight = far / distance;
                away.0 += i64::from(way.x) * weight;
                away.1 += i64::from(way.y) * weight;
            }
            let away = Way::of(away.0, away.1).unwrap_or(self.body.facing);
            mind.run = [0, 1, 7, 2, 6, 3, 5]
                .into_iter()
                .map(|turn| away.turned(turn))
                .find(|&way| self.open(way, 3 * CELL));
            mind.look = LOOK_EVERY;
        }
        let way = mind.run?;
        Some(Act {
            facing: Some(way),
            go: Some((way, rules().pace.running)),
            ..Act::still(mind)
        })
    }
}
