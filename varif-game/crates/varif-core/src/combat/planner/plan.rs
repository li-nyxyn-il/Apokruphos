//! Planning a side's moves: morale, breaking, stalking and fighting.

use super::*;

/// One fighter's planned round and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorPlan {
    pub plan: Plan,
    pub reason: ReasonTag,
}

/// A side's planned round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SidePlans {
    pub plans: BTreeMap<ActorKey, ActorPlan>,
    /// Fighters that broke at this planning. [`AiMemory::apply`] records
    /// them.
    pub broke: BTreeSet<ActorKey>,
}

impl SidePlans {
    pub fn orders(&self) -> BTreeMap<ActorKey, Plan> {
        self.plans
            .iter()
            .map(|(key, p)| (*key, p.plan.clone()))
            .collect()
    }

    pub fn reasons(&self) -> BTreeMap<ActorKey, ReasonTag> {
        self.plans.iter().map(|(key, p)| (*key, p.reason)).collect()
    }
}

/// A fighter's health as the other side sees it: 4 bands, 3 the highest
/// (fair perception, Decided 8 Dec 2026). 0 is under a quarter.
pub fn health_band(fighter: &Combatant) -> u8 {
    let max = u64::from(fighter.max_health.max(1));
    let health = u64::from(fighter.health.min(fighter.max_health));
    // The band is the number of whole quarters, with full health in the top.
    ((health * 4 / max).min(3)) as u8
}

/// How worn down `target` looks to `attacker`, in the same 4 bands as
/// [`health_band`]: its resilience when the attacker drains it (a spirit,
/// C7; AI design 8.1), else its health. Resilience is taken against the
/// base, or more when the target has more.
pub fn pool_band(attacker: &Combatant, target: &Combatant) -> u8 {
    if !attacker.drains() {
        return health_band(target);
    }
    let max = u64::from(target.resilience.max(crate::BASE_RESILIENCE).max(1));
    ((u64::from(target.resilience) * 4 / max).min(3)) as u8
}

/// True when health is below `percent` of the maximum, by cross-multiplying.
pub(super) fn below(fighter: &Combatant, percent: u32) -> bool {
    u64::from(fighter.health) * 100 < u64::from(fighter.max_health) * u64::from(percent)
}

/// The draw for one planning decision of `actor` this round.
pub(in crate::combat) fn ai_draw(fight: &Fight, actor: ActorKey, index: u64) -> u64 {
    fight.draw(OUTSIDE_SUB_STEPS, actor, Purpose::Ai, index)
}

/// Opponents on their feet beyond `side`'s own count.
pub(super) fn outnumbered_by(fight: &Fight, side: Side) -> i32 {
    let (allies, foes) = fight
        .fighters
        .values()
        .filter(|f| f.is_up())
        .fold((0, 0), |(a, o), f| {
            if f.side == side {
                (a + 1, o)
            } else {
                (a, o + 1)
            }
        });
    (foes - allies).max(0)
}

/// Morale at planning: stored morale plus the situation as it stands.
pub fn morale_now(fight: &Fight, memory: &AiMemory, me: &Combatant) -> i32 {
    let outnumbered = outnumbered_by(fight, me.side).min(MAX_OUTNUMBERED);
    let led = memory
        .leader_of(fight, me.side)
        .filter(|leader| *leader != me.key)
        .and_then(|leader| fight.fighter(leader))
        .is_some_and(Combatant::is_up);
    let lead = if led { LEADER_UP } else { 0 };
    (memory.morale_of(me) + outnumbered * OUTNUMBERED + lead).clamp(0, MAX_MORALE)
}

/// Whether `me` breaks at this planning. Morale is checked once a round,
/// at planning, so every draw stays in the planning stream (AI design 6.2).
pub(in crate::combat) fn breaks(
    fight: &Fight,
    memory: &AiMemory,
    me: &Combatant,
    def: &ArchetypeDef,
) -> bool {
    if def.steadfast {
        return false;
    }
    if def.timid {
        return true;
    }
    if let Some(scattered) = pack_scattered(fight, memory, me) {
        return scattered;
    }
    if def.break_below_health > 0 && below(me, def.break_below_health) {
        return true;
    }
    if def.breaks_outnumbered && outnumbered_by(fight, me.side) > 0 {
        return true;
    }
    let morale = morale_now(fight, memory, me);
    let mut chance = if morale <= def.break_at {
        BREAK_CHANCE + BREAK_CHANCE_PER_POINT * (def.break_at - morale)
    } else {
        0
    };
    if memory.shaken.contains(&me.side) {
        // The leader fell or half the group is down: everyone rolls, the
        // steadier the less likely to go. PLACEHOLDER.
        chance = chance.max((MAX_MORALE - morale) / 2);
    }
    chance > 0
        && roll_chance(
            ai_draw(fight, me.key, D_MORALE),
            chance.clamp(0, 100) as u32,
        )
}

/// Whether the pack `me` hunts with has lost the heart to go on: its leader
/// is down, or more than half of it is (Casimir, 31 Dec 2026: "Wolves should
/// not run away unless you kill their alpha or over half their pack"). Until
/// then nothing makes one of them run. `None` for one that hunts alone.
fn pack_scattered(fight: &Fight, memory: &AiMemory, me: &Combatant) -> Option<bool> {
    let hunts = |f: &&Combatant| f.side == me.side && memory.def_of(f).pack;
    let pack: Vec<&Combatant> = fight.fighters.values().filter(hunts).collect();
    if pack.len() < 2 || !pack.iter().any(|f| f.key == me.key) {
        return None;
    }
    let leads = |f: &Combatant| memory.profiles.get(&f.key).is_some_and(|p| p.leader);
    let led_no_more = pack.iter().any(|f| leads(f) && !f.is_up());
    let down = pack.iter().filter(|f| !f.is_up()).count();
    Some(led_no_more || 2 * down > pack.len())
}

/// Plans every fighter of `side` on their feet, from the fight as it stands
/// and its saved memory.
pub fn plan_side(fight: &Fight, side: Side) -> SidePlans {
    let memory = &fight.ai;
    let mut out = SidePlans::default();
    let mine: Vec<&Combatant> = fight
        .fighters
        .values()
        .filter(|f| f.is_up() && f.side == side)
        .collect();
    let mut broken = BTreeSet::new();
    for me in &mine {
        if memory.broken.contains(&me.key) {
            broken.insert(me.key);
        } else if breaks(fight, memory, me, &memory.def_of(me)) {
            broken.insert(me.key);
            out.broke.insert(me.key);
        }
    }
    // A pack breaks as one.
    let pack: Vec<ActorKey> = mine
        .iter()
        .filter(|f| memory.def_of(f).pack && !memory.def_of(f).steadfast)
        .map(|f| f.key)
        .collect();
    if pack.iter().any(|key| broken.contains(key)) {
        for key in pack {
            if broken.insert(key) {
                out.broke.insert(key);
            }
        }
    }
    let reading = (memory.difficulty.prediction != Prediction::Off)
        .then(|| super::super::tactics::Reading::new(fight, side));
    // Spirits someone on this side already means to speak to this round.
    let mut spoken_to = BTreeSet::new();
    for me in mine {
        let profile = memory.profile(me);
        let def = memory.def(profile.archetype);
        let planned = if me.bound.is_some() {
            // Held by the naming: it can neither leave nor turn from the
            // speaker, whatever its nerve.
            plan_fighting(fight, me, &profile, &def)
        } else if memory.daylight && me.is_immaterial() {
            // Wraiths withdraw at dawn (Fauna 6.8): out of the fight. A
            // kryptid fights on (AI design 8.3).
            ActorPlan {
                plan: if fight.grid.exits.is_empty() {
                    Plan::of([Order::Defend])
                } else {
                    Plan::of([Order::Flee])
                },
                reason: ReasonTag::Withdraw,
            }
        } else if memory.unaware.contains(&me.key) {
            ActorPlan {
                plan: Plan::of([Order::Hold; SUB_STEPS as usize]),
                reason: ReasonTag::Unaware,
            }
        } else if broken.contains(&me.key) {
            plan_broken(fight, me, &profile, &def)
        } else if let Some((target, mut rite)) = plan_rite(fight, me, &profile, &def, &spoken_to) {
            spoken_to.insert(target);
            with_condition(fight, me, &def, &mut rite);
            rite
        } else if let Some(stalk) = stalking(fight, reading.as_ref(), me, &def, &broken) {
            stalk
        } else if let Some(reading) = &reading {
            let mut planned = reading.plan(me, &profile, morale_now(fight, memory, me));
            with_condition(fight, me, &def, &mut planned);
            planned
        } else {
            plan_fighting(fight, me, &profile, &def)
        };
        out.plans.insert(me.key, planned);
    }
    out
}

/// True when `me`'s side has lost its leader (Downed or yielded) and fewer
/// than half of it are still on their feet (AI design 6.2).
pub(super) fn routed(fight: &Fight, me: &Combatant) -> bool {
    let Some(leader) = fight.ai.leader_of(fight, me.side) else {
        return false;
    };
    let fell = fight
        .fighter(leader)
        .is_some_and(|f| matches!(f.standing, Standing::Downed | Standing::Yielded));
    let group = fight.fighters.values().filter(|f| f.side == me.side);
    let (all, up) = group.fold((0, 0), |(all, up), f| {
        (all + 1, up + usize::from(f.is_up()))
    });
    fell && 2 * up < all
}

pub(super) fn plan_broken(
    fight: &Fight,
    me: &Combatant,
    profile: &AiProfile,
    def: &ArchetypeDef,
) -> ActorPlan {
    use super::super::tactics::{safest_cell, way_out, WayOut};
    let way = way_out(fight, me);
    if profile.yields && !def.animal {
        let cornered = match way {
            WayOut::None => true,
            WayOut::Cut(n) => n <= CORNERED_SUB_STEPS,
            WayOut::Free => false,
        } || routed(fight, me);
        let willing = fight.ai.difficulty.yield_willingness_pct;
        if def.on_break == BreakResponse::Yield
            || (cornered && roll_chance(ai_draw(fight, me.key, D_YIELD), willing))
        {
            return ActorPlan {
                plan: Plan::of([Order::Yield]),
                reason: ReasonTag::Yield,
            };
        }
    }
    let defend = ActorPlan {
        plan: Plan::of([Order::Defend; 6]),
        reason: ReasonTag::Defend,
    };
    let back_off = |reason: ReasonTag| {
        safest_cell(fight, me)
            .filter(|cell| *cell != me.cell)
            .map(|cell| ActorPlan {
                plan: Plan::of([Order::MoveToTile { cell }]),
                reason,
            })
    };
    match def.on_break {
        BreakResponse::Freeze => defend,
        BreakResponse::Withdraw => back_off(ReasonTag::Withdraw).unwrap_or(defend),
        BreakResponse::Flee | BreakResponse::Yield => match way {
            WayOut::Free => ActorPlan {
                plan: Plan::of([Order::Flee]),
                reason: ReasonTag::Flee,
            },
            // The way can be cut: get clear first and run next round. With
            // nowhere clearer to go, run for it anyway.
            WayOut::Cut(_) => back_off(ReasonTag::BreakOff).unwrap_or(ActorPlan {
                plan: Plan::of([Order::Flee]),
                reason: ReasonTag::Flee,
            }),
            WayOut::None => defend,
        },
    }
}

/// A stalker's plan while its pack is not yet in position: close to Far
/// of the target and wait there. `None` once every pack fighter is within
/// Far, or when an opponent is already on it.
pub(super) fn stalking(
    fight: &Fight,
    reading: Option<&super::super::tactics::Reading>,
    me: &Combatant,
    def: &ArchetypeDef,
    broken: &BTreeSet<ActorKey>,
) -> Option<ActorPlan> {
    if !def.stalk {
        return None;
    }
    let opponents = || {
        fight
            .fighters
            .values()
            .filter(|o| o.is_up() && o.side != me.side)
    };
    if opponents().any(|o| RangeBand::Near.reaches(me.cell, o.cell)) {
        return None;
    }
    let target = reading
        .and_then(|r| r.intent.focus)
        .and_then(|key| fight.fighter(key))
        .or_else(|| opponents().min_by_key(|o| (me.cell.distance(o.cell), o.key)))?;
    let in_position = fight
        .fighters
        .values()
        .filter(|f| f.is_up() && f.side == me.side && !broken.contains(&f.key))
        .filter(|f| fight.ai.def_of(f).pack)
        .all(|f| RangeBand::Far.reaches(f.cell, target.cell));
    if in_position {
        return None;
    }
    let plan = if RangeBand::Far.reaches(me.cell, target.cell) {
        Plan::of([Order::Hold])
    } else {
        Plan::of([Order::MoveToActor {
            target: target.key,
            band: RangeBand::Far,
        }])
    };
    Some(ActorPlan {
        plan,
        reason: ReasonTag::Reposition,
    })
}

/// A rite for `me` to speak, and the spirit it is for. The spirit `me`
/// holds comes first, whatever the odds are now: the naming is spent if
/// nobody finishes it. Otherwise the nearest spirit that would answer, at
/// [`RITE_ODDS_TO_TRY`] or better and not in `spoken_to`. Both halves go in
/// the plan, so a wrong first half is tried again. `None` for anyone who
/// does not know the litany.
pub(super) fn plan_rite(
    fight: &Fight,
    me: &Combatant,
    profile: &AiProfile,
    def: &ArchetypeDef,
    spoken_to: &BTreeSet<ActorKey>,
) -> Option<(ActorKey, ActorPlan)> {
    let holds = |o: &Combatant| o.bound.is_some_and(|b| b.by == me.key);
    let target = fight
        .fighters
        .values()
        .filter(|o| o.is_up() && o.side != me.side && o.spirit.is_some())
        .filter(|o| me.may_strike(o.key) && me.rite_unmoved(o).is_none())
        .filter(|o| {
            let odds = me.rite_odds(o).map_or(0, |odds| odds.chance);
            odds > 0 && (holds(o) || (odds >= RITE_ODDS_TO_TRY && !spoken_to.contains(&o.key)))
        })
        // A follow goes wherever the spirit goes, so a leashed fighter
        // speaks only from where it stands.
        .filter(|o| {
            def.leash.is_none_or(|leash| {
                RITE_REACH.reaches(me.cell, o.cell) && profile.post.distance(o.cell) <= leash
            })
        })
        .min_by_key(|o| (!holds(o), me.cell.distance(o.cell), o.key))?;
    let rite = Order::Rite { target: target.key };
    let mut orders = vec![rite; 2];
    if !RITE_REACH.reaches(me.cell, target.cell) {
        orders.insert(
            0,
            Order::MoveToActor {
                target: target.key,
                band: RITE_REACH,
            },
        );
    }
    Some((
        target.key,
        ActorPlan {
            plan: Plan::of(orders),
            reason: ReasonTag::Rite,
        },
    ))
}

/// The opponent `me` goes for, if any: by the archetype's focus, inside its
/// leash, with ties broken by one keyed draw.
pub(super) fn pick_target<'a>(
    fight: &'a Fight,
    me: &Combatant,
    profile: &AiProfile,
    def: &ArchetypeDef,
) -> Option<&'a Combatant> {
    let mut scored: Vec<((u8, u32), &Combatant)> = fight
        .fighters
        .values()
        .filter(|o| o.is_up() && o.side != me.side && me.can_harm(o))
        .filter(|o| me.may_strike(o.key))
        .filter(|o| {
            def.leash
                .is_none_or(|leash| profile.post.distance(o.cell) <= leash)
        })
        .map(|o| {
            let distance = me.cell.distance(o.cell);
            let key = match def.focus {
                Focus::Nearest => (0, distance),
                Focus::Weakest => (pool_band(me, o), distance),
            };
            (key, o)
        })
        .collect();
    let best = scored.iter().map(|(score, _)| *score).min()?;
    scored.retain(|(score, _)| *score == best);
    // `scored` is in ActorKey order, so the draw picks the same fighter on
    // every machine.
    let pick = ai_draw(fight, me.key, D_TARGET_TIE) % scored.len() as u64;
    Some(scored[pick as usize].1)
}

pub(super) fn plan_fighting(
    fight: &Fight,
    me: &Combatant,
    profile: &AiProfile,
    def: &ArchetypeDef,
) -> ActorPlan {
    let Some(target) = pick_target(fight, me, profile, def) else {
        // Nobody to go for: a leashed fighter goes back to its post, the
        // rest wait.
        if me.cell != profile.post && fight.grid.walkable(profile.post) {
            return ActorPlan {
                plan: Plan::of([Order::MoveToTile { cell: profile.post }]),
                reason: ReasonTag::Reposition,
            };
        }
        return ActorPlan {
            plan: Plan::of([Order::Hold]),
            reason: ReasonTag::Hold,
        };
    };
    let ranged = me.weapon.is_ranged();
    let light = Order::Attack {
        target: target.key,
        heavy: false,
    };
    let in_reach = me.weapon.reach.reaches(me.cell, target.cell);
    let engaged = fight
        .fighters
        .values()
        .any(|o| o.is_up() && o.side != me.side && RangeBand::Engaged.reaches(me.cell, o.cell));

    let mut planned =
        if def.defend_below_health > 0 && engaged && below(me, def.defend_below_health) {
            // Hurt and in the thick of it: guard between strikes.
            ActorPlan {
                plan: Plan::of([Order::Defend, light, Order::Defend, Order::Defend]),
                reason: ReasonTag::Defend,
            }
        } else if in_reach {
            let heavy = !ranged && def.heavy_opener && me.fatigue >= HEAVY_FATIGUE_FLOOR;
            let orders = if heavy {
                vec![
                    Order::Attack {
                        target: target.key,
                        heavy: true,
                    },
                    light,
                ]
            } else {
                vec![light, light, light]
            };
            ActorPlan {
                plan: Plan::of(orders),
                reason: ReasonTag::Strike,
            }
        } else {
            let band = if ranged {
                me.weapon.reach
            } else {
                RangeBand::Engaged
            };
            ActorPlan {
                plan: Plan::of([
                    Order::MoveToActor {
                        target: target.key,
                        band,
                    },
                    light,
                    light,
                ]),
                reason: ReasonTag::Pursue,
            }
        };
    with_condition(fight, me, def, &mut planned);
    planned
}

/// The archetype's standing condition, if it has one and there is a way
/// out.
pub(super) fn with_condition(
    fight: &Fight,
    me: &Combatant,
    def: &ArchetypeDef,
    planned: &mut ActorPlan,
) {
    if fight.ai.difficulty.use_conditions
        && def.flee_below_health > 0
        && fight.grid.nearest_exit(me.cell).is_some()
    {
        planned.plan = std::mem::take(&mut planned.plan).when(
            Trigger::HealthBelow {
                percent: def.flee_below_health,
            },
            Order::Flee,
        );
    }
}
