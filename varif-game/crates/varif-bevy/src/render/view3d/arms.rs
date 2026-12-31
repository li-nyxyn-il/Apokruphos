//! What a fighter in a fight in real time holds, and how their arms move with
//! the fight's own timing ([`super::skirmish`] draws it).
//!
//! PLACEHOLDER shapes: Casimir's models replace them.

use bevy::prelude::*;
use varif_core::combat::live::{Body, Doing, Live};
use varif_core::combat::{Combatant, DamageKind, Weapon, WeaponClass};
use varif_core::Material;

use super::rig::EYE_HEIGHT;
use super::tactical::painted_as;
use crate::render::palette::Palette;

/// How high an arrow flies, and how far back a string is drawn, in metres.
pub(super) const ARROW_HEIGHT: f32 = 1.4;
pub(super) const DRAW: f32 = 0.45;
/// How big a hand is, in metres.
pub(super) const HAND: f32 = 0.11;

/// What someone holds, as far as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Held {
    Fists,
    Dagger,
    Sword,
    Axe,
    Club,
    Spear,
    Pike,
    Bow,
}

impl Held {
    /// What `fighter` holds, which reaches as far as `body` says.
    pub(super) fn of(fighter: &Combatant, body: &Body) -> Option<Held> {
        if fighter.mob.is_some() {
            return None;
        }
        if fighter.weapon == Weapon::FISTS {
            return Some(Held::Fists);
        }
        let reach = body.handling.reach;
        Some(match (fighter.weapon.class, fighter.weapon.kind) {
            (WeaponClass::Bow, _) => Held::Bow,
            (WeaponClass::Spear, _) if reach > 170 => Held::Pike,
            (WeaponClass::Spear, _) => Held::Spear,
            (WeaponClass::Blade, _) if reach < 90 => Held::Dagger,
            (WeaponClass::Blade, _) => Held::Sword,
            (WeaponClass::Brawl, DamageKind::Cut) => Held::Axe,
            (WeaponClass::Brawl, _) => Held::Club,
        })
    }

    /// Its shape, pointing up from the hand at the origin.
    pub(super) fn mesh(self, palette: &Palette) -> Mesh {
        let part = |size: Vec3, middle: Vec3, swatch: &str, material: Material| {
            let block = Cuboid::from_size(size).mesh().build();
            painted_as(
                block.translated_by(middle),
                palette,
                palette.swatch(swatch),
                material,
            )
        };
        let steel = |size, middle| part(size, middle, "Pearl White", Material::Steel);
        let wood = |size, middle| part(size, middle, "Bronze Dark", Material::Wood);
        let pole = |long: f32, below: f32| {
            let middle = Vec3::Y * (long / 2.0 - below);
            wood(Vec3::new(0.05, long, 0.05), middle)
        };
        // The hand that holds it.
        let hand = part(Vec3::splat(HAND), Vec3::ZERO, "Skin Light", Material::Skin);
        let (mut mesh, more) = match self {
            Held::Fists => return hand,
            Held::Dagger | Held::Sword => {
                let long = if self == Held::Dagger { 0.35 } else { 0.9 };
                let blade = Vec3::new(0.035, long, 0.08);
                let guard = Vec3::new(0.05, 0.04, 0.22);
                (
                    wood(Vec3::new(0.05, 0.18, 0.05), Vec3::ZERO),
                    vec![
                        steel(guard, Vec3::Y * 0.1),
                        steel(blade, Vec3::Y * (0.1 + long / 2.0)),
                    ],
                )
            }
            Held::Axe => (
                pole(0.85, 0.1),
                vec![steel(
                    Vec3::new(0.05, 0.22, 0.26),
                    Vec3::new(0.0, 0.62, -0.12),
                )],
            ),
            Held::Club => (
                pole(0.75, 0.1),
                vec![wood(Vec3::new(0.12, 0.35, 0.12), Vec3::Y * 0.5)],
            ),
            Held::Spear | Held::Pike => {
                let long = if self == Held::Spear { 2.1 } else { 3.6 };
                let below = long * 0.35;
                let tip = Vec3::Y * (long - below + 0.1);
                (
                    pole(long, below),
                    vec![steel(Vec3::new(0.04, 0.26, 0.09), tip)],
                )
            }
            Held::Bow => {
                // Three straight limbs and the string.
                let limb = |up: f32, lean: f32| {
                    let limb = Cuboid::new(0.045, 0.55, 0.05).mesh().build();
                    let limb = limb.rotated_by(Quat::from_rotation_x(lean));
                    let brown = palette.swatch("Bronze Dark");
                    painted_as(
                        limb.translated_by(Vec3::new(0.0, up, 0.08)),
                        palette,
                        brown,
                        Material::Wood,
                    )
                };
                let string = Vec3::new(0.012, 1.4, 0.012);
                (
                    wood(Vec3::new(0.05, 0.4, 0.06), Vec3::ZERO),
                    vec![
                        limb(0.43, 0.3),
                        limb(-0.43, -0.3),
                        part(string, Vec3::Z * 0.17, "Pearl White", Material::Cloth),
                    ],
                )
            }
        };
        for part in more.into_iter().chain([hand]) {
            mesh.merge(&part).expect("both have the same attributes");
        }
        mesh
    }
}

/// How far through `doing` is, `share` of the way into its next tick: how far
/// wound up, how far struck out, and how far back after, each 0 to 1.
pub(super) fn through(doing: Doing, share: f32) -> (f32, f32, f32) {
    let done = |left: u32, of: u32| ((of - left) as f32 + share) / of.max(1) as f32;
    match doing {
        Doing::Winding { left, of } => (done(left, of).min(1.0), 0.0, 0.0),
        Doing::Recovering { left, of } => {
            // The blow itself is the first third.
            let done = done(left, of);
            let back = ((done - 0.33) / 0.67).clamp(0.0, 1.0);
            (1.0, (done / 0.33).min(1.0), back)
        }
        Doing::Ready
        | Doing::Guarding
        | Doing::Changing { .. }
        | Doing::Grabbing { .. }
        | Doing::Speaking { .. } => (0.0, 0.0, 0.0),
    }
}

/// Where the hand holds `held` and how it points, from the feet of someone
/// facing north, or from the eye of the player in first person.
pub fn pose_of(held: Held, doing: Doing, share: f32, first_person: bool) -> Transform {
    let (wound, out, back) = through(doing, share);
    let hand = if first_person {
        Vec3::new(0.32, EYE_HEIGHT - 0.32, -0.6)
    } else {
        Vec3::new(0.42, 1.05, -0.25)
    };
    // A drawn bow is held out and tilted, so as not to hide whom it is for.
    let bow = if first_person {
        Vec3::new(-0.12, ARROW_HEIGHT, -1.0)
    } else {
        Vec3::new(-0.08, ARROW_HEIGHT, -0.7)
    };
    let cant = Quat::from_rotation_z(-0.5);
    // Leaning forward from upright by so much.
    let lean = |angle: f32| Quat::from_rotation_x(-angle);
    let turn = Quat::from_rotation_y;
    let rest = match held {
        Held::Fists => (hand + Vec3::Y * 0.12, Quat::IDENTITY),
        Held::Spear | Held::Pike => (hand, lean(1.35)),
        Held::Bow => (Vec3::new(-0.3, hand.y + 0.1, -0.45), lean(0.1)),
        _ => (hand, lean(0.7)),
    };
    let guard = (Vec3::new(0.25, hand.y + 0.15, -0.5), {
        Quat::from_rotation_z(1.1) * lean(0.2)
    });
    let (drawn, struck) = match held {
        Held::Spear | Held::Pike | Held::Dagger | Held::Fists => (
            (hand + Vec3::Z * 0.45, lean(1.5)),
            (hand + Vec3::new(-0.2, 0.15, -0.85), lean(1.57)),
        ),
        Held::Bow => ((bow, cant), (bow + Vec3::Z * 0.05, cant * lean(0.15))),
        _ => (
            (hand + Vec3::new(0.15, 0.4, 0.15), turn(0.9) * lean(-0.5)),
            (hand + Vec3::new(-0.55, -0.1, -0.25), turn(1.0) * lean(1.6)),
        ),
    };
    let between = |a: (Vec3, Quat), b: (Vec3, Quat), t: f32| (a.0.lerp(b.0, t), a.1.slerp(b.1, t));
    let (at, rotation) = match doing {
        Doing::Guarding => guard,
        Doing::Ready | Doing::Grabbing { .. } => rest,
        // Drawn up from the hip.
        Doing::Changing { left, of } => {
            let hip = (Vec3::new(rest.0.x, hand.y - 0.9, 0.1), lean(-0.6));
            let done = ((of - left) as f32 + share) / of.max(1) as f32;
            between(hip, rest, done.min(1.0))
        }
        // Held up before them while they speak.
        Doing::Speaking { .. } => (Vec3::new(0.1, hand.y + 0.25, -0.55), Quat::IDENTITY),
        Doing::Winding { .. } => between(rest, drawn, wound * (2.0 - wound)),
        Doing::Recovering { .. } if back > 0.0 => between(struck, rest, back),
        Doing::Recovering { .. } => between(drawn, struck, out),
    };
    Transform::from_translation(at).with_rotation(rotation)
}

/// How far out the player's arms are, 0 to 1, `share` of the way into the
/// next tick: all the way with someone in hand.
pub(super) fn arms_of(live: &Live, share: f32) -> f32 {
    let me = live.player.and_then(|player| live.bodies.get(&player));
    match me.map(|body| body.doing) {
        _ if live.grip.is_some() => 1.0,
        Some(Doing::Grabbing { left, of }) => {
            (((of - left) as f32 + share) / of.max(1) as f32).min(1.0)
        }
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blow goes back, out and home again without a jump, whatever is held,
    /// and a sword strikes from one side to the other.
    #[test]
    fn a_weapon_moves_with_the_blow() {
        let (wind, recover) = (6, 10);
        let stages = (0..wind)
            .map(|gone| Doing::Winding {
                left: wind - gone,
                of: wind,
            })
            .chain((0..recover).map(|gone| Doing::Recovering {
                left: recover - gone,
                of: recover,
            }));
        for held in [Held::Fists, Held::Sword, Held::Axe, Held::Spear, Held::Bow] {
            let mut last = pose_of(held, Doing::Ready, 0.0, false);
            let mut sides = Vec::new();
            for doing in stages.clone() {
                for share in [0.0, 0.25, 0.5, 0.75] {
                    let now = pose_of(held, doing, share, false);
                    let tip = |pose: &Transform| pose.transform_point(Vec3::Y);
                    let moved = tip(&now).distance(tip(&last));
                    assert!(moved < 0.7, "{held:?} jumps {moved} at {doing:?}");
                    sides.push(tip(&now).x);
                    last = now;
                }
            }
            if held == Held::Sword {
                assert!(sides.iter().any(|x| *x > 0.6) && sides.iter().any(|x| *x < -0.6));
            }
            let rest = pose_of(held, Doing::Ready, 0.0, false);
            assert!(rest.translation.distance(last.translation) < 0.1);
        }
    }
}
