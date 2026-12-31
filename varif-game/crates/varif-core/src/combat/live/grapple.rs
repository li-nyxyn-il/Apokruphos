//! Taking hold of someone, in a fight in real time.
//!
//! The player reaches for whoever is right in front of them, and body against
//! body decides whether they get hold ([`Live::gets_the_better`]): the bigger,
//! the fresher and the more skilled. Someone held goes where the player goes
//! and can neither strike, guard nor run, but tries every second to break
//! free, and any blow that harms the player gives them another try. The player
//! throws them down, where they lie for a while and anyone's blows find them
//! more easily, or tells them to give up, or lets them go.

use super::*;

/// Whom the player holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grip {
    pub of: ActorKey,
    /// Ticks they have been held.
    since: u32,
}

/// Draws of [`Purpose::Ai`] made on a tick.
const D_GRAB: u64 = 104;
const D_STRUGGLE: u64 = 105;
const D_HURT_STRUGGLE: u64 = 106;
const D_SURRENDER: u64 = 107;

impl Body {
    /// Whether they lie where they were thrown.
    pub fn is_floored(&self) -> bool {
        self.floored > 0
    }
}

impl Live {
    /// Whether `key` can do nothing for themselves now: held, or thrown down.
    pub(super) fn is_helpless(&self, key: ActorKey) -> bool {
        self.grip.is_some_and(|grip| grip.of == key)
            || self.bodies.get(&key).is_some_and(Body::is_floored)
    }

    /// Whether `a` gets the better of `b`, body against body.
    fn gets_the_better(&self, fight: &Fight, (a, b): (ActorKey, ActorKey), draw: u64) -> bool {
        let rules = &rules().grapple;
        let (me, them) = (&fight.fighters[&a], &fight.fighters[&b]);
        let more = |mine: u32, theirs: u32| i64::from(mine) - i64::from(theirs);
        let chance = i64::from(rules.even)
            + more(me.size.into(), them.size.into()) * i64::from(rules.for_size)
            + more(me.vitality(), them.vitality()) * i64::from(rules.for_vitality) / 100
            + more(me.level, them.level) * i64::from(rules.for_level);
        let draw = fight.draw(self.moment(), a, Purpose::Ai, draw);
        roll_chance(draw, chance.clamp(5, 95) as u32)
    }

    /// Whom the player would take hold of if they reached out now.
    pub fn within_grasp(&self, fight: &Fight) -> Option<ActorKey> {
        let (me, body) = self.player_body(fight)?;
        let rules = &rules().grapple;
        let reach = i64::from(rules.reach) * CELL / 100;
        self.bodies
            .iter()
            .filter_map(|(&key, there)| {
                let them = fight.fighter(key)?;
                let far = body.at.distance(there.at) - radius(me) - radius(them);
                let faced = Way::between(body.at, there.at)
                    .is_none_or(|way| body.facing.covers(way, rules.arc));
                let foe = them.is_up() && them.side != me.side;
                (foe && faced && far <= reach).then_some((far, key))
            })
            .min()
            .map(|(_, key)| key)
    }

    /// The player's grasp closes on whoever is there.
    pub(super) fn grasp(&mut self, fight: &Fight, events: &mut Vec<CombatEvent>) {
        let Some((by, who)) = self.player.zip(self.within_grasp(fight)) else {
            return;
        };
        let (me, them) = (&fight.fighters[&by], &fight.fighters[&who]);
        if them.is_immaterial() {
            events.push(CombatEvent::StrikeWhiffed {
                attacker: by,
                target: who,
                reason: WhiffReason::PassedThrough,
            });
            return;
        }
        let too_big = them.size > me.size + 1;
        let how = if !too_big && self.gets_the_better(fight, (by, who), D_GRAB) {
            self.grip = Some(Grip { of: who, since: 0 });
            Grasp::Taken
        } else {
            Grasp::Slipped
        };
        events.push(CombatEvent::Grappled { by, who, how });
    }

    /// Goes on with whom the player holds, as their `hand` has it, and lets
    /// those thrown down get up again.
    pub(super) fn wrestle(
        &mut self,
        fight: &mut Fight,
        ground: &dyn Footing,
        hand: Option<&Hand>,
        events: &mut Vec<CombatEvent>,
    ) {
        for body in self.bodies.values_mut().filter(|body| body.floored > 0) {
            body.floored -= 1;
            body.doing = Doing::Ready;
            body.went = (0, 0);
        }
        let (Some(by), Some(mut grip)) = (self.player, self.grip) else {
            return;
        };
        let who = grip.of;
        let both = [by, who].map(|key| fight.fighter(key).is_some_and(Combatant::is_up));
        if both != [true, true] {
            self.grip = None;
            return;
        }
        let rules = &rules().grapple;
        let ends = |live: &mut Live, how: Grasp, events: &mut Vec<CombatEvent>| {
            live.grip = None;
            events.push(CombatEvent::Grappled { by, who, how });
        };
        // At arm's length in front of the player, wherever they go.
        let apart = radius(&fight.fighters[&by]) + radius(&fight.fighters[&who]);
        let me = self.bodies[&by];
        let body = self.bodies.get_mut(&who).expect("who is held");
        let to = me.at.along(me.facing, apart);
        let was = body.at;
        body.at = slide(ground, was, to.x - was.x, to.y - was.y);
        body.went = (body.at.x - was.x, body.at.y - was.y);
        body.facing = Way::between(body.at, me.at).unwrap_or(body.facing);
        body.doing = Doing::Ready;
        body.floored = 0;
        if body.at.distance(me.at) > apart + CELL {
            // Something stands between them.
            return ends(self, Grasp::BrokeFree, events);
        }
        grip.since += 1;
        self.grip = Some(grip);
        let tires = |fight: &mut Fight, key: ActorKey, by: u32| {
            let fighter = fight.fighters.get_mut(&key).expect("up");
            fighter.fatigue = fighter.fatigue.saturating_sub(by);
        };
        if hand.is_some_and(|hand| hand.strike) {
            let body = self.bodies.get_mut(&who).expect("who is held");
            body.floored = rules.lies_for;
            let me = self.bodies.get_mut(&by).expect("the player");
            let of = rules.wind * 2;
            (me.doing, me.pressed) = (Doing::Recovering { left: of, of }, 0);
            tires(fight, who, rules.throw_tires);
            return ends(self, Grasp::Thrown, events);
        }
        if hand.is_some_and(|hand| hand.grab) {
            return ends(self, Grasp::LetGo, events);
        }
        if grip.since.is_multiple_of(rules.tires_every) {
            tires(fight, by, 1);
        }
        if !grip.since.is_multiple_of(TICKS_PER_SECOND) {
            return;
        }
        if hand.is_some_and(|hand| hand.guard) && self.surrenders(fight, who) {
            let them = fight.fighters.get_mut(&who).expect("up");
            them.standing = Standing::Yielded;
            self.grip = None;
            events.push(CombatEvent::Yielded { actor: who });
            return;
        }
        tires(fight, who, rules.struggle_tires);
        self.struggle(fight, D_STRUGGLE, events);
    }

    /// Whom the player holds tries to break free.
    fn struggle(&mut self, fight: &Fight, draw: u64, events: &mut Vec<CombatEvent>) {
        let (Some(by), Some(grip)) = (self.player, self.grip) else {
            return;
        };
        let tries = fight.draw(self.moment(), grip.of, Purpose::Ai, draw);
        if !roll_chance(tries, rules().grapple.struggles) {
            return;
        }
        if self.gets_the_better(fight, (by, grip.of), draw) {
            return;
        }
        self.grip = None;
        let me = self.bodies.get_mut(&by).expect("the player");
        let of = rules().grapple.wind * 2;
        me.doing = Doing::Recovering { left: of, of };
        events.push(CombatEvent::Grappled {
            by,
            who: grip.of,
            how: Grasp::BrokeFree,
        });
    }

    /// The player was harmed: whom they hold has another try.
    pub(super) fn shaken(&mut self, fight: &Fight, events: &mut Vec<CombatEvent>) {
        let harmed = events.iter().any(|event| {
            matches!(event, CombatEvent::AttackResolved { target, hit: true, .. }
                if Some(*target) == self.player)
        });
        if harmed {
            self.struggle(fight, D_HURT_STRUGGLE, events);
        }
    }

    /// Whether someone held gives up when told to: the sooner the more they
    /// are hurt, and if they have lost heart. No animal does, nor anyone who
    /// never would.
    fn surrenders(&self, fight: &Fight, who: ActorKey) -> bool {
        let them = &fight.fighters[&who];
        let profile = fight.ai.profile(them);
        if !profile.yields || fight.ai.def(profile.archetype).animal {
            return false;
        }
        let rules = &rules().grapple;
        let left = them.health * 100 / them.max_health.max(1);
        let hurt = 100u32.saturating_sub(left) * rules.gives_up_hurt / 100;
        let afraid = if fight.ai.broken.contains(&who) {
            rules.gives_up_afraid
        } else {
            0
        };
        let draw = fight.draw(self.moment(), who, Purpose::Ai, D_SURRENDER);
        roll_chance(draw, (rules.gives_up + hurt + afraid).min(100))
    }
}
