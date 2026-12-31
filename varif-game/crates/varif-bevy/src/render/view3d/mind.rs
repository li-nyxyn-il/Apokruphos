//! What goes on in the heads of those who follow the player (Casimir, 31 Dec
//! 2026: "make it behavioral and dynamic instead of deterministic and over
//! scripted").
//!
//! - **Wants.** Each follower has a few wants that change with what they do
//!   ([`Wants`]): their legs tire on their feet and rest in a seat, they miss
//!   company until they have talked, and grow curious until they have looked
//!   at something. How fast, and how far they range, is their own
//!   ([`Temper`]).
//! - **Choosing.** Whoever is done with one thing weighs what there is to do
//!   here ([`Mind::choose`]): each choice counts for as much as they want it,
//!   with some luck. Nobody has a list of things to go through.
//! - **On the road** they amble along at a spot of their own that changes,
//!   walk over to look at a tree or an animal, fall in beside someone, stand
//!   a moment, and hurry after the party when it has got ahead.
//! - **In camp** they sit until they have rested, warm themselves, visit
//!   someone, see to the animals, the bags or their bed, and stroll. Someone
//!   with work in the evening does more of it.
//! - **What comes up** goes before what they were doing: whoever is spoken to
//!   or looked at close by stands and turns to the player, and with beasts
//!   that attack near they close up.
//!
//! This file knows no ground, people or models: [`super::company`] tells it
//! what is there ([`Scene`]). Nothing here touches the game's rules or is
//! saved. PLACEHOLDER numbers. Distances are in cells, speeds in cells a
//! second.

use bevy::math::DVec2;
use varif_core::{Job, PersonId};

use std::f64::consts::{PI, TAU};

/// How fast they go when nothing presses.
const STROLL: f64 = 0.65;
/// The least speed someone hurries at.
const RUN: f64 = 2.4;
/// How far from the party an even-tempered person ranges before they hurry
/// after it.
pub(super) const RANGE: f64 = 8.0;
/// The party goes at less than this when it stands still.
const STILL: f64 = 0.12;
/// How near people come to each other, and to the player.
const ELBOW_ROOM: f64 = 0.5;
const PLAYERS_ROOM: f64 = 0.75;
/// The strip behind the player that the camera looks along.
const SIGHT_LINE: f64 = 2.2;
const SIGHT_WIDTH: f64 = 0.5;
/// The longest step they are moved by at once, in seconds.
const STEP: f64 = 0.1;

/// A few draws of luck, each person's own.
#[derive(Clone, Copy, Debug)]
pub(super) struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66)
    }

    /// From 0 up to 1.
    pub fn draw(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.draw()
    }

    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> Option<&'a T> {
        from.get((self.draw() * from.len() as f64) as usize)
    }
}

/// What someone is like. Each is around 1.
#[derive(Clone, Copy, Debug)]
struct Temper {
    roams: f64,
    talks: f64,
    wonders: f64,
    tires: f64,
}

/// What someone wants, each from 0 to 1.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wants {
    pub rest: f64,
    pub company: f64,
    pub wonder: f64,
}

/// What someone is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Doing {
    /// Going along with the party, so far ahead of it and to its right.
    Amble { ahead: f64, right: f64 },
    /// Walking over to a place near by, to be there.
    Stroll { to: DVec2 },
    /// Standing about, facing some way.
    Stand { heading: f64 },
    /// Looking at `thing`, from `from`.
    Look { thing: DVec2, from: DVec2 },
    /// With someone, walking or talking.
    With { whom: PersonId },
    /// Hurrying after the party.
    CatchUp,
    /// Close to the party, facing a danger.
    CloseUp { danger: DVec2 },
    /// The player is there for them.
    Attend,
    /// In their own seat by the fire, or going to it.
    Sit,
    /// Busy at `at` with something at `with`.
    Work { at: DVec2, with: DVec2 },
}

impl Doing {
    /// Whether it is the same kind of thing.
    fn is_like(self, other: Doing) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

/// Someone else, as a mind sees them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Other {
    pub id: PersonId,
    pub at: DVec2,
    pub going: DVec2,
    /// Whether they have time for a talk.
    pub free: bool,
}

/// The camp, as those in it see it.
#[derive(Clone, Debug, Default)]
pub(super) struct Camp {
    /// Whose seat is where, and the fire before it.
    pub seats: Vec<(PersonId, DVec2, DVec2)>,
    pub fires: Vec<DVec2>,
    /// The animals, the bags and the beds.
    pub chores: Vec<DVec2>,
    pub work: Vec<(PersonId, Job)>,
    /// How far from the first fire its grounds go.
    pub reach: f64,
    /// Whether it is time to sleep.
    pub late: bool,
}

/// Finds something to look at near a point, and says whether one goes up to it.
pub(super) type Sight<'a> = dyn Fn(DVec2, &mut Dice) -> Option<(DVec2, bool)> + 'a;

/// How long someone waits for the player who looks at them, in seconds.
const PATIENCE: f64 = 6.0;

/// What is around someone.
pub(super) struct Scene<'a> {
    pub party: DVec2,
    /// Where the party is, for them: the player, or the last wagon.
    pub centre: DVec2,
    /// How the party moves, evened out over a moment.
    pub going: DVec2,
    /// The way it went last, a unit long.
    pub way: DVec2,
    /// The way the player looks, a unit long.
    pub looks: DVec2,
    pub talks_to: Option<PersonId>,
    pub danger: Option<DVec2>,
    /// They ride, and need more room.
    pub mounted: bool,
    pub others: &'a [Other],
    /// The middles of wagons to keep clear of.
    pub wagons: &'a [DVec2],
    pub camp: Option<&'a Camp>,
    /// Whether one can walk straight from one point to another.
    pub joins: &'a dyn Fn(DVec2, DVec2) -> bool,
    /// Something to look at near a point, and whether one goes up to it.
    pub sight: &'a Sight<'a>,
    /// Where to go from a point to come after the party by the way it went.
    pub after: &'a dyn Fn(DVec2) -> DVec2,
}

impl Scene<'_> {
    fn is_still(&self) -> bool {
        self.going.length() < STILL
    }

    fn right(&self) -> DVec2 {
        DVec2::new(-self.way.y, self.way.x)
    }

    fn other(&self, id: PersonId) -> Option<&Other> {
        self.others.iter().find(|other| other.id == id)
    }
}

/// One follower: where they are, what they want and what they do.
#[derive(Clone, Debug)]
pub(super) struct Mind {
    pub id: PersonId,
    pub at: DVec2,
    pub going: DVec2,
    /// Clockwise from north, in radians.
    pub heading: f64,
    pub doing: Doing,
    pub wants: Wants,
    /// Whether they sit in their seat.
    pub seated: bool,
    /// How long they keep at it, in seconds, once they are there.
    left: f64,
    /// How long the player has looked at them, in seconds.
    looked_at: f64,
    /// How long they have not got on.
    stuck: f64,
    /// The side they go round things by.
    hand: f64,
    temper: Temper,
    dice: Dice,
}

/// Clockwise from north.
pub(super) fn heading_of(way: DVec2) -> f64 {
    way.x.atan2(-way.y)
}

fn along(heading: f64) -> DVec2 {
    DVec2::new(heading.sin(), -heading.cos())
}

impl Mind {
    pub fn new(id: PersonId, at: DVec2, heading: f64) -> Mind {
        let mut dice = Dice::new(u64::from(id.0) + 1);
        let mut near_one = || dice.between(0.6, 1.4);
        let temper = Temper {
            roams: near_one(),
            talks: near_one(),
            wonders: near_one(),
            tires: near_one(),
        };
        let wants = Wants {
            rest: dice.between(0.1, 0.5),
            company: dice.between(0.0, 0.8),
            wonder: dice.between(0.0, 0.8),
        };
        Mind {
            id,
            at,
            going: DVec2::ZERO,
            heading,
            doing: Doing::Stand { heading },
            wants,
            seated: false,
            left: dice.between(0.0, 4.0),
            looked_at: 0.0,
            stuck: 0.0,
            hand: if dice.draw() < 0.5 { -1.0 } else { 1.0 },
            temper,
            dice,
        }
    }

    /// Sat in a camp that was there before the view was: some time into it.
    pub fn sat_down(&mut self, seat: DVec2, fire: DVec2) {
        (self.at, self.going, self.seated) = (seat, DVec2::ZERO, true);
        self.heading = heading_of(fire - seat);
        self.doing = Doing::Sit;
        self.left = self.dice.between(3.0, 45.0);
    }

    /// How far from the party they go before they hurry after it.
    fn range(&self, scene: &Scene) -> f64 {
        RANGE * self.temper.roams * if scene.mounted { 1.4 } else { 1.0 }
    }

    /// Whether they cannot get to the party by themselves.
    pub fn is_lost(&self) -> bool {
        self.doing == Doing::CatchUp && self.stuck > 6.0
    }

    /// Whether they have time for someone.
    pub fn is_free(&self) -> bool {
        !matches!(
            self.doing,
            Doing::CatchUp | Doing::CloseUp { .. } | Doing::Attend | Doing::With { .. }
        )
    }

    /// Lets `seconds` pass.
    pub fn live(&mut self, scene: &Scene, seconds: f64) {
        let mut left = seconds.min(1.0);
        while left > 0.0 {
            let step = left.min(STEP);
            self.want(scene, step);
            self.notice(scene, step);
            self.act(scene, step);
            left -= step;
        }
    }

    /// Their wants change with what they do.
    fn want(&mut self, scene: &Scene, seconds: f64) {
        let Temper {
            talks,
            wonders,
            tires,
            ..
        } = self.temper;
        let speed = self.going.length();
        let rests = match (self.seated, scene.mounted) {
            (true, _) => -1.0 / 60.0,
            (_, true) => 0.0,
            _ if speed < STILL => tires / 150.0,
            _ => tires * (1.0 + speed) / 180.0,
        };
        let company = match self.doing {
            Doing::With { .. } | Doing::Attend => -1.0 / 14.0,
            _ => talks / 50.0,
        };
        let wonder = match self.doing {
            Doing::Look { .. } | Doing::Work { .. } => -1.0 / 12.0,
            Doing::Stroll { .. } => -1.0 / 40.0,
            _ => wonders / 45.0,
        };
        let wants = &mut self.wants;
        for (want, change) in [
            (&mut wants.rest, rests),
            (&mut wants.company, company),
            (&mut wants.wonder, wonder),
        ] {
            *want = (*want + change * seconds).clamp(0.0, 1.0);
        }
    }

    /// What comes up goes before what they were doing.
    fn notice(&mut self, scene: &Scene, seconds: f64) {
        let from_party = self.at - scene.party;
        let far = self.at.distance(scene.centre);
        let looked_at = scene.is_still()
            && from_party.length() < 2.4
            && from_party.normalize_or_zero().dot(scene.looks) > 0.94;
        // Nobody waits for ever for the player to speak, and it is a while
        // before they look up again.
        self.looked_at = if looked_at {
            self.looked_at + seconds
        } else {
            (self.looked_at - 0.2 * seconds).clamp(0.0, PATIENCE)
        };
        let expects = looked_at && self.looked_at < PATIENCE;
        if scene.talks_to == Some(self.id) {
            self.set(Doing::Attend, 1.5);
        } else if let Some(danger) = scene.danger {
            self.set(Doing::CloseUp { danger }, 2.0);
        } else if expects && !self.seated {
            self.set(Doing::Attend, 1.0);
        } else if scene.camp.is_none() {
            let caught_up = far < 0.55 * self.range(scene);
            match self.doing {
                Doing::CatchUp if caught_up => self.left = 0.0,
                Doing::CatchUp => self.left = 1.0,
                _ if far > self.range(scene) => self.set(Doing::CatchUp, 1.0),
                // What belongs in a camp is left there.
                Doing::Sit | Doing::Work { .. } => self.left = 0.0,
                // The party has set off again.
                Doing::Stroll { .. } if !scene.is_still() => self.left = 0.0,
                _ => {}
            }
        }
        if self.left <= 0.0 {
            self.choose(scene);
        }
    }

    fn set(&mut self, doing: Doing, seconds: f64) {
        self.doing = doing;
        self.left = seconds;
        self.stuck = 0.0;
    }

    /// Picks what to do next: what they want the most, with some luck.
    pub fn choose(&mut self, scene: &Scene) {
        let mut options = match scene.camp {
            Some(camp) => self.in_camp(scene, camp),
            None => self.on_the_road(scene),
        };
        for (doing, weight, _) in &mut options {
            // Something else is welcome. Sitting on and going along are not
            // the kind of thing one has had enough of.
            let again = doing.is_like(self.doing) && !matches!(doing, Doing::Amble { .. });
            *weight *= self.dice.between(0.5, 1.5) * if again { 0.35 } else { 1.0 };
        }
        let best = options.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
        let heading = self.heading;
        let (doing, _, seconds) = best.unwrap_or((Doing::Stand { heading }, 0.0, 3.0));
        self.set(doing, seconds);
    }

    fn on_the_road(&mut self, scene: &Scene) -> Vec<(Doing, f64, f64)> {
        let Wants {
            rest,
            company,
            wonder,
        } = self.wants;
        let still = scene.is_still();
        let roams = self.temper.roams * if scene.mounted { 1.4 } else { 1.0 };
        let dice = &mut self.dice;
        let side = if dice.draw() < 0.5 { -1.0 } else { 1.0 };
        let mut options = Vec::new();
        if still {
            let out = DVec2::from_angle(dice.between(0.0, TAU)) * dice.between(1.6, 6.0) * roams;
            let to = scene.centre + out;
            if (scene.joins)(self.at, to) {
                options.push((Doing::Stroll { to }, 0.8, dice.between(2.0, 7.0)));
            }
        } else {
            let ahead = dice.between(-5.0, 3.0) * roams;
            let right = side * dice.between(1.1, 4.5) * roams;
            let amble = Doing::Amble { ahead, right };
            options.push((amble, 1.0, dice.between(6.0, 16.0)));
        }
        let heading = heading_of(self.at - scene.party) + dice.between(-1.2, 1.2);
        let stands = if still { 0.8 } else { 0.3 };
        options.push((
            Doing::Stand { heading },
            stands + 0.4 * rest,
            dice.between(2.0, 6.0) * if still { 1.8 } else { 1.0 },
        ));
        let from = self.at + scene.going * 2.0;
        if let Some((thing, go)) = (scene.sight)(from, dice) {
            // An arm's length short of it.
            let short = (thing - self.at).clamp_length_max(1.0) * 0.8;
            let from = if go { thing - short } else { self.at };
            options.push((
                Doing::Look { thing, from },
                1.6 * wonder,
                dice.between(3.0, 8.0),
            ));
        }
        options.extend(self.visit(scene, 1.5 * company, 10.0));
        options
    }

    /// Going over to somebody who is `near` and has time.
    fn visit(&mut self, scene: &Scene, weight: f64, near: f64) -> Option<(Doing, f64, f64)> {
        let there = |other: &&Other| other.free && other.at.distance(self.at) < near;
        let free: Vec<Other> = scene.others.iter().filter(there).copied().collect();
        let whom = self.dice.pick(&free)?.id;
        let seconds = self.dice.between(8.0, 22.0);
        Some((Doing::With { whom }, weight, seconds))
    }

    fn in_camp(&mut self, scene: &Scene, camp: &Camp) -> Vec<(Doing, f64, f64)> {
        let Wants {
            rest,
            company,
            wonder,
        } = self.wants;
        let hearth = camp.fires.first().copied().unwrap_or(scene.party);
        let work = camp.work.iter().find(|(who, _)| *who == self.id);
        let work = work.map(|&(_, work)| work);
        let up = if camp.late { 0.35 } else { 1.0 };
        let dice = &mut self.dice;
        let mut options = Vec::new();
        if camp.seats.iter().any(|(who, ..)| *who == self.id) {
            let sits = 0.45 + 1.5 * rest + if camp.late { 0.6 } else { 0.0 };
            options.push((Doing::Sit, sits, dice.between(25.0, 80.0)));
        }
        let beside = |thing: DVec2, off: f64, dice: &mut Dice| {
            let out = DVec2::from_angle(dice.between(0.0, TAU)) * off;
            Doing::Work {
                at: thing + out,
                with: thing,
            }
        };
        if let Some(&fire) = dice.pick(&camp.fires) {
            let cooks = if work == Some(Job::Cook) { 1.6 } else { 0.5 };
            let warm = beside(fire, 0.95, dice);
            options.push((warm, cooks * up, dice.between(8.0, 25.0)));
        }
        if let Some(&chore) = dice.pick(&camp.chores) {
            let does = beside(chore, 1.0, dice);
            options.push((does, 0.9 * wonder * up, dice.between(6.0, 18.0)));
        }
        // Out to the edge of the light, to look into the dark.
        let out = DVec2::from_angle(dice.between(0.0, TAU));
        let far = dice.between(0.6, 1.0) * camp.reach;
        let looks_out = Doing::Look {
            thing: hearth + out * (far + 10.0),
            from: hearth + out * far,
        };
        let watches = match work {
            Some(Job::Watch) => 2.0,
            Some(Job::Scout) => 1.2,
            _ => 0.7 * wonder * up,
        };
        options.push((looks_out, watches, dice.between(8.0, 30.0)));
        let to = hearth + DVec2::from_angle(dice.between(0.0, TAU)) * dice.between(2.0, camp.reach);
        options.push((
            Doing::Stroll { to },
            0.8 * wonder * up,
            dice.between(1.0, 5.0),
        ));
        let tends = if work == Some(Job::Tend) { 0.8 } else { 0.0 };
        options.extend(self.visit(scene, (1.4 * company + tends) * up, 40.0));
        options
    }

    /// Where they want to be, which way they face there, and how fast they
    /// go to it.
    fn aim(&self, scene: &Scene) -> (DVec2, Option<f64>, f64) {
        let pace = scene.going.length();
        let hurries = RUN.max(1.5 * pace);
        let faces = |to: DVec2| Some(heading_of(to - self.at));
        match self.doing {
            Doing::Amble { ahead, right } => {
                let to = scene.centre + scene.way * ahead + scene.right() * right;
                (to, None, 1.35 * pace + 0.4)
            }
            Doing::Stroll { to } => (to, None, STROLL),
            Doing::Stand { heading } => (self.at, Some(heading), STROLL),
            Doing::Look { thing, from } => {
                let speed = STROLL.max(1.1 * pace);
                (from, faces(thing), speed)
            }
            Doing::With { whom } => match scene.other(whom) {
                Some(other) if other.going.length() > STILL => {
                    // Side by side, on the side they are on already.
                    let way = other.going.normalize();
                    let right = DVec2::new(-way.y, way.x);
                    let side = (self.at - other.at).dot(right);
                    let to = other.at + right * 0.7 * side.signum();
                    (to, None, 1.4 * other.going.length() + 0.4)
                }
                Some(other) => {
                    let off = (self.at - other.at).normalize_or(DVec2::X) * 0.8;
                    (other.at + off, faces(other.at), STROLL.max(pace))
                }
                None => (self.at, None, STROLL),
            },
            Doing::CatchUp => ((scene.after)(self.at), None, hurries),
            Doing::CloseUp { danger } => {
                let out = (self.at - scene.centre).normalize_or(DVec2::X) * 1.4;
                let to = if self.seat(scene).is_some() {
                    self.at
                } else {
                    scene.centre + out
                };
                (to, faces(danger), hurries)
            }
            Doing::Attend => (self.at, faces(scene.party), STROLL),
            Doing::Sit => match self.seat(scene) {
                Some((seat, fire)) => (seat, Some(heading_of(fire - seat)), STROLL),
                None => (self.at, None, STROLL),
            },
            Doing::Work { at, with } => (at, faces(with), STROLL),
        }
    }

    fn seat(&self, scene: &Scene) -> Option<(DVec2, DVec2)> {
        let mut seats = scene.camp?.seats.iter();
        let seat = seats.find(|(who, ..)| *who == self.id)?;
        Some((seat.1, seat.2))
    }

    /// Goes where they want to be for `seconds`.
    fn act(&mut self, scene: &Scene, seconds: f64) {
        let sits = self.doing == Doing::Sit;
        let talks_sitting = self.seated && self.doing == Doing::Attend;
        if self.seated && !sits && !talks_sitting {
            self.seated = false;
        }
        if talks_sitting {
            self.left -= seconds;
            return;
        }
        let (to, faces, top) = self.aim(scene);
        let way = to - self.at;
        if sits && way.length() < 0.2 {
            (self.at, self.going, self.seated) = (to, DVec2::ZERO, true);
            self.heading = faces.unwrap_or(self.heading);
            self.left -= seconds;
            return;
        }
        // With somebody on the move they go as fast, and close the gap.
        let along_with = match self.doing {
            Doing::Amble { .. } => scene.going,
            Doing::With { whom } => scene.other(whom).map_or(DVec2::ZERO, |o| o.going),
            _ => DVec2::ZERO,
        };
        let there = way.length() < 0.25;
        let wanted = if there && along_with == DVec2::ZERO {
            DVec2::ZERO
        } else {
            (along_with + way * 1.2).clamp_length_max(top)
        };
        // Nobody makes room any more on the last step to their seat.
        let clear = if sits && way.length() < 1.0 {
            DVec2::ZERO
        } else {
            self.keeping_clear(scene)
        };
        let wanted = wanted + clear;
        self.going += (wanted - self.going) * (1.0 - (-seconds * 5.0).exp());
        if self.going.length() < 0.03 {
            self.going = DVec2::ZERO;
        }
        let on = self.step(scene, seconds);
        let hindered = !there && !on;
        self.stuck = if hindered { self.stuck + seconds } else { 0.0 };
        // What they came for begins when they are there. Going along with
        // someone is what they do from the start.
        // Held off by others beside the place is there too.
        let held = way.length() < 1.2 && self.going.length() < STILL && !sits;
        let busy = there
            || held
            || !matches!(
                self.doing,
                Doing::Stroll { .. } | Doing::Look { .. } | Doing::Work { .. } | Doing::Sit
            );
        if busy {
            self.left -= seconds;
        } else if self.stuck > 1.5 {
            self.left = 0.0;
        }
        let faces = match self.going.length() > 0.2 {
            true => Some(heading_of(self.going)),
            false => faces,
        };
        if let Some(faces) = faces {
            let turn = (faces - self.heading + PI).rem_euclid(TAU) - PI;
            self.heading += turn * (1.0 - (-seconds * 6.0).exp());
        }
    }

    /// How they move out of others' way, and out of the player's sight line.
    fn keeping_clear(&self, scene: &Scene) -> DVec2 {
        let wide = if scene.mounted { 1.8 } else { 1.0 };
        let aside = |from: DVec2, room: f64| {
            let off = self.at - from;
            let near = (room - off.length()).max(0.0);
            // Two on the very same spot part all the same.
            off.normalize_or(along(f64::from(self.id.0))) * near * 4.0
        };
        let mut push = aside(scene.party, PLAYERS_ROOM * wide);
        for other in scene.others {
            push += aside(other.at, ELBOW_ROOM * wide);
        }
        for &wagon in scene.wagons {
            push += aside(wagon, 1.5);
        }
        if let Some(camp) = scene.camp {
            for &fire in &camp.fires {
                push += aside(fire, 0.7);
            }
        }
        let off = self.at - scene.party;
        let behind = -off.dot(scene.looks);
        if (0.0..SIGHT_LINE).contains(&behind) {
            let across = off + scene.looks * behind;
            let near = (SIGHT_WIDTH * wide - across.length()).max(0.0);
            let right = DVec2::new(-scene.looks.y, scene.looks.x);
            push += across.normalize_or(right * self.hand) * near * 4.0;
        }
        push
    }

    /// Moves them on, round what is in the way. Whether they got anywhere.
    fn step(&mut self, scene: &Scene, seconds: f64) -> bool {
        let go = self.going * seconds;
        if go == DVec2::ZERO {
            return false;
        }
        // Whoever stands where nobody can may leave it.
        let caught = !(scene.joins)(self.at, self.at);
        for turn in [0.0, 0.5, 1.0, 1.5, -0.5, -1.0, -1.5] {
            let way = DVec2::from_angle(turn * self.hand).rotate(go);
            // A little ahead, so that they do not brush along a wall.
            let ahead = way.normalize_or_zero() * 0.15;
            if caught || (scene.joins)(self.at, self.at + way + ahead) {
                self.at += way;
                self.going = way / seconds;
                if turn < 0.0 {
                    self.hand = -self.hand;
                }
                return true;
            }
        }
        self.going = DVec2::ZERO;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A party on open ground, and those who follow it.
    struct Stage {
        party: DVec2,
        going: DVec2,
        danger: Option<DVec2>,
        camp: Option<Camp>,
        talks_to: Option<PersonId>,
        minds: Vec<Mind>,
    }

    impl Stage {
        fn new(people: u32) -> Stage {
            let minds = (1..=people).map(|i| {
                let at = DVec2::new(f64::from(i) - 3.0, 2.0);
                Mind::new(PersonId(i), at, 0.0)
            });
            Stage {
                party: DVec2::ZERO,
                going: DVec2::ZERO,
                danger: None,
                camp: None,
                talks_to: None,
                minds: minds.collect(),
            }
        }

        fn pass(&mut self, seconds: f64, joins: &dyn Fn(DVec2, DVec2) -> bool) {
            self.party += self.going * seconds;
            let others: Vec<Other> = (self.minds.iter())
                .map(|mind| Other {
                    id: mind.id,
                    at: mind.at,
                    going: mind.going,
                    free: mind.is_free(),
                })
                .collect();
            let party = self.party;
            for mind in &mut self.minds {
                let others: Vec<Other> = { others.iter() }
                    .filter(|o| o.id != mind.id)
                    .copied()
                    .collect();
                let sight = |from: DVec2, dice: &mut Dice| {
                    let off = DVec2::from_angle(dice.between(0.0, TAU)) * 4.0;
                    Some((from + off, true))
                };
                let scene = Scene {
                    party,
                    centre: party,
                    going: self.going,
                    way: self.going.normalize_or(DVec2::NEG_Y),
                    looks: DVec2::NEG_Y,
                    talks_to: self.talks_to,
                    danger: self.danger,
                    mounted: false,
                    others: &others,
                    wagons: &[],
                    camp: self.camp.as_ref(),
                    joins,
                    sight: &sight,
                    after: &|_| party,
                };
                mind.live(&scene, seconds);
            }
        }
    }

    fn open(_: DVec2, _: DVec2) -> bool {
        true
    }

    fn camp(people: u32) -> Camp {
        let seat = |i: u32| {
            let at = DVec2::from_angle(f64::from(i) * TAU / f64::from(people)) * 2.0;
            (PersonId(i), at, DVec2::ZERO)
        };
        Camp {
            seats: (1..=people).map(seat).collect(),
            fires: vec![DVec2::ZERO],
            chores: vec![DVec2::new(6.0, 0.0), DVec2::new(0.0, 7.0)],
            work: vec![(PersonId(1), Job::Watch)],
            reach: 9.0,
            late: false,
        }
    }

    /// On the road they range about, each to do something of their own, and
    /// nobody is left behind at any pace.
    #[test]
    fn they_wander_along_the_road_and_keep_up() {
        for pace in [0.8, 1.5, 3.0] {
            let mut stage = Stage::new(5);
            stage.going = DVec2::new(pace, 0.0);
            let (mut kinds, mut spread) = (Vec::new(), Vec::new());
            for frame in 0..6000 {
                stage.pass(1.0 / 30.0, &open);
                for mind in &stage.minds {
                    let far = mind.at.distance(stage.party);
                    assert!(far < 2.5 * RANGE, "{pace}: {far} at {frame}");
                    if frame % 30 == 0 {
                        spread.push(mind.at - stage.party);
                        if !kinds.iter().any(|k: &Doing| k.is_like(mind.doing)) {
                            kinds.push(mind.doing);
                        }
                    }
                }
            }
            assert!(kinds.len() >= 4, "{kinds:?}");
            let far = spread.iter().filter(|off| off.length() > 3.0).count();
            assert!(far * 3 > spread.len(), "{pace}: {far} of {}", spread.len());
            let ahead = spread.iter().filter(|off| off.x > 0.5).count();
            assert!(ahead * 20 > spread.len(), "{pace}: {ahead} ahead");
        }
    }

    /// While the party stands about, so do they, here and there.
    #[test]
    fn they_walk_about_while_the_party_stands_still() {
        let mut stage = Stage::new(5);
        let from: Vec<DVec2> = stage.minds.iter().map(|mind| mind.at).collect();
        let mut walked = vec![0.0; 5];
        let mut together = 0;
        for _ in 0..90 * 30 {
            let before: Vec<DVec2> = stage.minds.iter().map(|mind| mind.at).collect();
            stage.pass(1.0 / 30.0, &open);
            let moving = stage.minds.iter().filter(|m| m.going.length() > 0.3);
            together += usize::from(moving.count() == 5);
            for (i, mind) in stage.minds.iter().enumerate() {
                walked[i] += mind.at.distance(before[i]);
                assert!(mind.at.distance(stage.party) < 2.0 * RANGE);
                let step = mind.at.distance(before[i]) * 30.0;
                assert!(step < 3.5, "nobody jumps: {step}");
            }
        }
        assert!(walked.iter().all(|&far| far > 4.0), "{walked:?}");
        assert!(together < 600, "not all at once: {together}");
        assert_ne!(from, stage.minds.iter().map(|m| m.at).collect::<Vec<_>>());
    }

    /// In camp everyone gets up now and then and sits down again, and there
    /// is always someone by the fire.
    #[test]
    fn they_get_up_in_camp_and_sit_down_again() {
        let mut stage = Stage::new(6);
        stage.party = DVec2::new(2.0, 0.3);
        stage.camp = Some(camp(6));
        let (mut sat, mut stood) = (vec![0; 6], vec![0; 6]);
        let mut kinds: Vec<Doing> = Vec::new();
        for _ in 0..15 * 60 * 10 {
            stage.pass(0.1, &open);
            for (i, mind) in stage.minds.iter().enumerate() {
                *if mind.seated {
                    &mut sat[i]
                } else {
                    &mut stood[i]
                } += 1;
                assert!(mind.at.length() < 12.0, "{}", mind.at);
                if !kinds.iter().any(|k| k.is_like(mind.doing)) {
                    kinds.push(mind.doing);
                }
            }
        }
        // Whoever has the watch sits the least.
        assert!(sat[0] > 100 && sat[1..].iter().all(|&s| s > 600), "{sat:?}");
        assert!(stood.iter().all(|&s| s > 600), "{stood:?}");
        assert!(kinds.len() >= 5, "{kinds:?}");
        // Whoever has the watch is up the most.
        assert!(stood[0] * 6 > stood.iter().sum::<i32>(), "{stood:?}");

        // Late at night they keep to their seats more.
        let up = |late| {
            let mut stage = Stage::new(6);
            let mut camp = camp(6);
            (camp.late, camp.work) = (late, Vec::new());
            stage.camp = Some(camp);
            let mut up = 0;
            for _ in 0..15 * 60 * 10 {
                stage.pass(0.1, &open);
                up += stage.minds.iter().filter(|mind| !mind.seated).count();
            }
            up
        };
        assert!(up(true) * 3 < up(false) * 2);
    }

    #[test]
    fn whoever_is_spoken_to_stays_and_turns_to_the_player() {
        let mut stage = Stage::new(3);
        stage.talks_to = Some(PersonId(2));
        for _ in 0..100 {
            stage.pass(0.1, &open);
        }
        let mind = &stage.minds[1];
        assert_eq!(mind.doing, Doing::Attend);
        assert_eq!(mind.going, DVec2::ZERO);
        let to_player = (stage.party - mind.at).normalize();
        assert!(along(mind.heading).dot(to_player) > 0.99);
    }

    #[test]
    fn they_close_up_when_there_is_danger() {
        let mut stage = Stage::new(5);
        for mind in &mut stage.minds {
            mind.at *= 4.0;
        }
        let danger = DVec2::new(0.0, -11.0);
        stage.danger = Some(danger);
        for _ in 0..80 {
            stage.pass(0.1, &open);
        }
        for mind in &stage.minds {
            assert!(mind.at.length() < 2.6, "{}", mind.at);
            let to_danger = (danger - mind.at).normalize();
            assert!(along(mind.heading).dot(to_danger) > 0.9);
        }
    }

    /// Nobody goes through a wall, and nobody sticks to one.
    #[test]
    fn they_go_round_a_wall_and_not_through_it() {
        let walled = |a: DVec2, b: DVec2| {
            let inside = |p: DVec2| (2.0..3.0).contains(&p.y) && p.x.abs() < 4.0;
            (0..=8).all(|i| !inside(a.lerp(b, f64::from(i) / 8.0)))
        };
        let mut stage = Stage::new(5);
        for mind in &mut stage.minds {
            mind.at = DVec2::new(mind.at.x, 1.0);
        }
        stage.going = DVec2::new(0.0, 1.2);
        // The party goes round by the east.
        for frame in 0..900 {
            stage.going = match frame {
                0..=130 => DVec2::new(1.2, 0.0),
                _ => DVec2::new(0.0, 1.2),
            };
            stage.pass(1.0 / 30.0, &walled);
            for mind in &stage.minds {
                assert!(walled(mind.at, mind.at), "{}", mind.at);
            }
        }
        let late = |mind: &&Mind| mind.at.distance(stage.party) > 2.0 * RANGE;
        assert_eq!(stage.minds.iter().filter(late).count(), 0);
    }
}
