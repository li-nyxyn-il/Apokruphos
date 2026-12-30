//! The shapes of the animals, built in code from a few numbers a species
//! (Fauna section 7: sizes and colours). Every one stands on y = 0 and faces
//! north (−Z), in metres.
//!
//! A shape is not a mesh yet: each corner knows how far it swings with a stride
//! and how far it dips when the animal feeds, so a herd of them can be posed
//! one by one and drawn as a single mesh ([`Drove`]).
//!
//! PLACEHOLDER: until there are animal models.

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use varif_core::mob::Family;
use varif_core::{MobDef, Season};

use super::super::surface::{pack_surface_vertex, SURFACE_ID_OBJECT_BASE};
use crate::render::palette::Palette;

/// One corner of a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    at: Vec3,
    normal: Vec3,
    colour: [f32; 4],
    /// How much it goes with its leg: 1 at the foot, 0 at the hip, and below 0
    /// for the legs that go the other way.
    swing: f32,
    /// How much of the way to the grass it goes when the animal feeds.
    nod: f32,
}

/// An animal's shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    corners: Vec<Corner>,
    triangles: Vec<u32>,
    /// Where the muzzle goes to feed.
    dip: Vec3,
    /// How far a foot goes from where it stands, in metres.
    stride: f32,
    /// The height of the body's middle, and half its width.
    pub middle: f32,
    pub girth: f32,
}

/// How one animal holds itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    /// Where in its stride it is, in radians.
    pub gait: f32,
    /// How long its stride is, 0 standing to 1.
    pub going: f32,
    /// How far its head is down, 0 to 1.
    pub feeding: f32,
}

/// A slice through a body, from the tail to the nose.
#[derive(Clone, Copy)]
struct Ring {
    z: f32,
    y: f32,
    /// Half its width and half its height.
    w: f32,
    h: f32,
    nod: f32,
}

const fn ring(z: f32, y: f32, w: f32, h: f32) -> Ring {
    Ring {
        z,
        y,
        w,
        h,
        nod: 0.0,
    }
}

impl Ring {
    const fn nods(self, nod: f32) -> Ring {
        Ring { nod, ..self }
    }
}

/// Builds a shape in the palette's colours.
struct Maker<'a> {
    palette: &'a Palette,
    shape: Shape,
}

impl Maker<'_> {
    fn colour(&self, name: &str) -> [f32; 4] {
        let swatch = self.palette.swatch(name);
        pack_surface_vertex(self.palette, swatch, SURFACE_ID_OBJECT_BASE, 0)
    }

    fn corner(&mut self, corner: Corner) -> u32 {
        self.shape.corners.push(corner);
        self.shape.corners.len() as u32 - 1
    }

    /// A body through `rings`, `sides` round, each stretch between two rings in
    /// its colour of `colours` (the last holds for the rest), closed at both
    /// ends.
    fn body(&mut self, sides: usize, rings: &[Ring], colours: &[&str]) {
        // Two rings share corners only where they share a colour: a colour is
        // a place on a ramp, and nothing lies between two of them.
        for (n, pair) in rings.windows(2).enumerate() {
            let colour = self.colour(colours[n.min(colours.len() - 1)]);
            let first = self.shape.corners.len() as u32;
            for ring in pair {
                for side in 0..sides {
                    let (sin, cos) = (TAU * (side as f32 + 0.5) / sides as f32).sin_cos();
                    let normal = Vec3::new(cos * ring.h, sin * ring.w, 0.0);
                    self.corner(Corner {
                        at: Vec3::new(cos * ring.w, ring.y + sin * ring.h, ring.z),
                        normal: normal.normalize_or(Vec3::Y),
                        colour,
                        swing: 0.0,
                        nod: ring.nod,
                    });
                }
            }
            let sides = sides as u32;
            for side in 0..sides {
                let next = (side + 1) % sides;
                let (a, b) = (first + side, first + next);
                self.shape
                    .triangles
                    .extend([a, b, b + sides, a, b + sides, a + sides]);
            }
            let mut close = |from: u32| {
                for side in 1..sides - 1 {
                    let fan = [from, from + side, from + side + 1];
                    self.shape.triangles.extend(fan);
                }
            };
            if n == 0 {
                close(first);
            }
            if n + 2 == rings.len() {
                close(first + sides);
            }
        }
    }

    /// A spike from `foot` to `tip`, `thick` at the foot: a horn, an ear, a
    /// tine, a tail.
    fn spike(&mut self, foot: Vec3, tip: Vec3, thick: f32, colour: &str, nod: f32) {
        let colour = self.colour(colour);
        let along = (tip - foot).normalize_or(Vec3::Y);
        let (u, v) = along.any_orthonormal_pair();
        let first = self.shape.corners.len() as u32;
        for i in 0..3 {
            let (sin, cos) = (TAU * i as f32 / 3.0).sin_cos();
            let out = u * cos + v * sin;
            self.corner(Corner {
                at: foot + out * thick,
                normal: out,
                colour,
                swing: 0.0,
                nod,
            });
        }
        self.corner(Corner {
            at: tip,
            normal: along,
            colour,
            swing: 0.0,
            nod,
        });
        for i in 0..3 {
            let next = first + (i + 1) % 3;
            self.shape.triangles.extend([first + i, next, first + 3]);
        }
    }

    /// The same on both sides.
    fn pair(&mut self, foot: Vec3, tip: Vec3, thick: f32, colour: &str, nod: f32) {
        self.spike(foot, tip, thick, colour, nod);
        let across = Vec3::new(-1.0, 1.0, 1.0);
        self.spike(foot * across, tip * across, thick, colour, nod);
    }

    /// Four legs `apart` from the middle, at `front` and `back`, up to `hip`.
    fn legs(
        &mut self,
        apart: f32,
        front: f32,
        back: f32,
        hip: f32,
        thick: f32,
        colours: [&str; 2],
    ) {
        for (x, z, way) in [
            (apart, front, 1.0),
            (-apart, front, -1.0),
            (apart, back, -1.0),
            (-apart, back, 1.0),
        ] {
            let heights = [hip * 1.15, hip * 0.45, 0.0];
            let girths = [thick * 1.5, thick * 0.8, thick * 0.75];
            for (part, colour) in colours.into_iter().enumerate() {
                let colour = self.colour(colour);
                let first = self.shape.corners.len() as u32;
                for end in [part, part + 1] {
                    for i in 0..4 {
                        let (sin, cos) = (TAU * (i as f32 + 0.5) / 4.0).sin_cos();
                        let out = Vec3::new(cos, 0.0, sin);
                        self.corner(Corner {
                            at: Vec3::new(x, heights[end], z) + out * girths[end] * 1.4,
                            normal: out,
                            colour,
                            swing: way * (1.0 - heights[end] / heights[0]),
                            nod: 0.0,
                        });
                    }
                }
                for i in 0..4 {
                    let next = (i + 1) % 4;
                    let (a, b) = (first + i, first + next);
                    self.shape.triangles.extend([a, b, b + 4, a, b + 4, a + 4]);
                }
            }
        }
        self.shape.stride = hip * 0.45;
    }
}

/// What tells one four-legged animal from the next.
struct Build {
    /// From rump to chest, and the height at the withers and at the rump.
    long: f32,
    withers: f32,
    rump: f32,
    /// Half the chest's width, and its depth.
    wide: f32,
    deep: f32,
    /// How deep the waist is against the chest.
    waist: f32,
    /// From the withers to the poll: forward and up.
    neck: (f32, f32),
    /// The neck's thickness against the chest's depth.
    nape: f32,
    /// Length and half the thickness of the head.
    head: (f32, f32),
    leg: f32,
    ears: f32,
    /// How long the tail is, and how far it hangs, 0 straight back to 1 down.
    tail: (f32, f32),
    coat: &'static str,
    rear: &'static str,
    sock: &'static str,
    face: &'static str,
    muzzle: &'static str,
    brush: &'static str,
}

/// A grazer the size of a deer, to change from.
const DEER: Build = Build {
    long: 1.15,
    withers: 1.0,
    rump: 1.02,
    wide: 0.19,
    deep: 0.44,
    waist: 0.8,
    neck: (0.28, 0.4),
    nape: 0.42,
    head: (0.34, 0.09),
    leg: 0.045,
    ears: 0.16,
    tail: (0.18, 0.7),
    coat: "Antique Bronze",
    rear: "Antique Bronze",
    sock: "Sandstone",
    face: "Antique Bronze",
    muzzle: "Bronze Dark",
    brush: "Ivory",
};

/// A hunter the size of a wolf, to change from.
const WOLF: Build = Build {
    long: 1.05,
    withers: 0.82,
    rump: 0.78,
    wide: 0.17,
    deep: 0.36,
    waist: 0.72,
    neck: (0.24, 0.16),
    nape: 0.7,
    head: (0.36, 0.11),
    leg: 0.045,
    ears: 0.12,
    tail: (0.45, 0.6),
    coat: "Cold Ashlar",
    rear: "Charcoal",
    sock: "Hair Mid",
    face: "Hair Mid",
    muzzle: "Charcoal",
    brush: "Charcoal",
};

impl Maker<'_> {
    /// A four-legged animal of `build`. Returns where its poll is, for what it
    /// wears on its head.
    fn four_legged(&mut self, build: &Build) -> Vec3 {
        let (half, depth) = (build.long / 2.0, build.deep / 2.0);
        let chest = build.withers - depth;
        let rump = build.rump - depth * 0.92;
        let belly = (chest + rump) / 2.0 + depth * (1.0 - build.waist) * 0.5;
        let (wide, waist) = (build.wide, build.waist);
        self.body(
            6,
            &[
                ring(half, rump, wide * 0.45, depth * 0.5),
                ring(half * 0.72, rump, wide * 0.95, depth * 0.92),
                ring(0.0, belly, wide * 0.96, depth * waist),
                ring(-half * 0.6, chest, wide, depth),
                ring(-half, chest + depth * 0.1, wide * 0.6, depth * 0.65),
            ],
            &[build.rear, build.rear, build.coat],
        );
        let nape = depth * build.nape;
        let root = ring(
            -half * 0.7,
            build.withers - depth * 0.75,
            wide * 0.6,
            nape * 1.25,
        );
        let poll = Vec3::new(
            0.0,
            build.withers + build.neck.1 - nape * 0.5,
            -half * 0.7 - build.neck.0,
        );
        let (long, thick) = build.head;
        self.body(
            5,
            &[
                root,
                ring(poll.z, poll.y - thick * 0.6, wide * 0.36, nape * 0.72).nods(0.8),
            ],
            &[build.coat],
        );
        let nose = poll.y - long * 0.32;
        self.body(
            5,
            &[
                ring(poll.z + thick * 0.7, poll.y, thick * 0.7, thick * 0.8).nods(0.8),
                ring(poll.z - long * 0.3, poll.y - thick * 0.3, thick, thick).nods(0.9),
                ring(poll.z - long * 0.72, nose, thick * 0.55, thick * 0.6).nods(1.0),
                ring(
                    poll.z - long,
                    nose - thick * 0.1,
                    thick * 0.42,
                    thick * 0.42,
                )
                .nods(1.0),
            ],
            &[build.face, build.face, build.muzzle],
        );
        let ear = poll + Vec3::new(thick * 0.6, thick * 0.6, 0.0);
        if build.ears > 0.0 {
            let tip = ear + Vec3::new(build.ears * 0.6, build.ears * 0.8, 0.02);
            self.pair(ear, tip, build.ears * 0.28, build.face, 0.8);
        }
        let (tail, hang) = build.tail;
        let dock = Vec3::new(0.0, build.rump - depth * 0.5, half * 0.95);
        let down = hang * PI / 2.0;
        let end = dock + Vec3::new(0.0, -down.sin(), down.cos()) * tail;
        self.spike(dock, end, 0.03 + tail * 0.12, build.brush, 0.0);
        let hip = build.withers - build.deep * 0.8;
        self.legs(
            wide * 0.62,
            -half * 0.66,
            half * 0.74,
            hip,
            build.leg,
            [build.rear, build.sock],
        );
        // The muzzle goes down to the grass and a little back.
        self.shape.dip = Vec3::new(0.0, thick - nose, long * 0.35);
        self.shape.middle = chest;
        self.shape.girth = wide;
        poll + Vec3::Y * thick * 0.6
    }

    /// Antlers from `poll`: full in autumn and winter, stumps in spring and
    /// summer (Fauna 8.9: one shedding rule for all that wear any).
    fn antlers(&mut self, poll: Vec3, apart: f32, high: f32, season: Season) {
        let foot = poll + Vec3::X * apart * 0.3;
        if matches!(season, Season::Spring | Season::Summer) {
            let stump = foot + Vec3::new(apart * 0.2, high * 0.2, 0.0);
            self.pair(foot, stump, high * 0.06, "Skin Light", 0.8);
            return;
        }
        let beam = foot + Vec3::new(apart, high * 0.55, high * 0.3);
        let thick = high * 0.05;
        self.pair(foot, beam, thick, "Skin Light", 0.8);
        let tips = [
            (0.0, Vec3::new(apart * 0.3, high * 0.45, -high * 0.35)),
            (0.45, Vec3::new(apart * 0.1, high * 0.4, -high * 0.3)),
            (0.75, Vec3::new(-apart * 0.1, high * 0.45, high * 0.05)),
        ];
        for (share, off) in tips {
            let from = foot.lerp(beam, share);
            self.pair(from, from + off, thick * 0.8, "Skin Light", 0.8);
        }
    }

    /// A bison: the hump, the dark shaggy forehand, the head hung low.
    fn bison(&mut self) {
        let (hind, fore) = ("Antique Bronze", "Bronze Dark");
        self.body(
            8,
            &[
                ring(1.3, 1.16, 0.16, 0.24),
                ring(1.05, 1.1, 0.38, 0.42),
                ring(0.35, 1.06, 0.45, 0.46),
                ring(-0.3, 1.18, 0.49, 0.62),
                ring(-0.72, 1.2, 0.46, 0.68),
                ring(-1.08, 1.1, 0.3, 0.46),
            ],
            &[hind, hind, hind, fore],
        );
        self.body(
            6,
            &[
                ring(-0.9, 1.08, 0.3, 0.42),
                ring(-1.25, 0.98, 0.27, 0.34).nods(0.6),
                ring(-1.6, 0.76, 0.17, 0.2).nods(1.0),
                ring(-1.7, 0.7, 0.13, 0.14).nods(1.0),
            ],
            &[fore, fore, "Warm Black"],
        );
        let horn = Vec3::new(0.22, 1.2, -1.22);
        self.pair(
            horn,
            horn + Vec3::new(0.24, 0.2, -0.02),
            0.07,
            "Hair Mid",
            0.6,
        );
        let beard = Vec3::new(0.0, 0.72, -1.3);
        self.spike(
            beard,
            beard + Vec3::new(0.0, -0.32, 0.04),
            0.14,
            "Warm Black",
            0.4,
        );
        let dock = Vec3::new(0.0, 1.3, 1.3);
        self.spike(dock, dock + Vec3::new(0.0, -0.6, 0.12), 0.06, fore, 0.0);
        self.legs(0.27, -0.62, 0.92, 0.72, 0.09, [fore, "Warm Black"]);
        self.shape.dip = Vec3::new(0.0, -0.5, 0.12);
        (self.shape.middle, self.shape.girth) = (1.1, 0.48);
    }

    /// A small round animal with its haunches up: `long` from tail to nose.
    fn small(&mut self, long: f32, ears: f32, coat: &str, under: &str, tail: &str) -> Vec3 {
        let r = long * 0.24;
        self.body(
            6,
            &[
                ring(long * 0.46, r * 0.8, r * 0.4, r * 0.4),
                ring(long * 0.24, r * 1.05, r * 0.8, r * 0.95),
                ring(-long * 0.1, r * 0.95, r * 0.65, r * 0.75),
                ring(-long * 0.24, r * 1.15, r * 0.4, r * 0.5).nods(0.3),
            ],
            &[coat],
        );
        let head = r * 1.55;
        self.body(
            5,
            &[
                ring(-long * 0.18, head, r * 0.36, r * 0.4).nods(0.8),
                ring(-long * 0.33, head, r * 0.42, r * 0.42).nods(0.9),
                ring(-long * 0.5, head - r * 0.2, r * 0.18, r * 0.18).nods(1.0),
            ],
            &[coat, under],
        );
        let poll = Vec3::new(r * 0.2, head + r * 0.3, -long * 0.24);
        self.pair(
            poll,
            poll + Vec3::new(ears * 0.3, ears, ears * 0.35),
            0.02 + ears * 0.12,
            coat,
            0.8,
        );
        let rump = Vec3::new(0.0, r * 1.1, long * 0.44);
        self.spike(
            rump,
            rump + Vec3::new(0.0, r * 0.7, r * 0.5),
            r * 0.65,
            tail,
            0.0,
        );
        self.legs(
            r * 0.45,
            -long * 0.18,
            long * 0.22,
            r * 0.7,
            r * 0.22,
            [coat, under],
        );
        self.shape.dip = Vec3::new(0.0, r * 0.2 - head, 0.0);
        (self.shape.middle, self.shape.girth) = (r, r * 0.7);
        poll * Vec3::new(0.0, 1.0, 1.0)
    }

    /// A bird on its feet, `long` from tail to beak.
    fn perched(&mut self, long: f32, coat: &str, breast: &str) {
        let r = long * 0.2;
        self.body(
            6,
            &[
                ring(long * 0.6, r * 1.4, r * 0.5, r * 0.12),
                ring(long * 0.15, r * 2.0, r * 0.8, r * 0.7),
                ring(-long * 0.15, r * 2.7, r * 0.8, r * 0.9),
                ring(-long * 0.24, r * 3.7, r * 0.45, r * 0.5).nods(0.8),
                ring(-long * 0.42, r * 3.7, r * 0.1, r * 0.1).nods(1.0),
            ],
            &[coat, coat, breast, "Ornament Gold"],
        );
        self.legs(
            r * 0.3,
            -long * 0.02,
            0.0,
            r * 1.4,
            r * 0.1,
            ["Ornament Gold"; 2],
        );
        self.shape.dip = Vec3::new(0.0, -r * 3.0, 0.0);
        (self.shape.middle, self.shape.girth) = (r * 2.2, r * 0.8);
    }
}

/// The shape of `def` in `season`, or `None` for a spirit, which has no body.
pub fn shape_of(def: &MobDef, palette: &Palette, season: Season) -> Option<Shape> {
    let mut maker = Maker {
        palette,
        shape: Shape::default(),
    };
    let make = &mut maker;
    match def.id.as_str() {
        "bison" => make.bison(),
        "deer" => {
            let poll = make.four_legged(&DEER);
            make.antlers(poll, 0.22, 0.5, season);
        }
        "elk" => {
            let poll = make.four_legged(&Build {
                long: 1.7,
                withers: 1.5,
                rump: 1.45,
                wide: 0.28,
                deep: 0.64,
                neck: (0.42, 0.5),
                head: (0.5, 0.13),
                leg: 0.065,
                coat: "Bronze Dark",
                rear: "Ornament Gold",
                sock: "Bronze Dark",
                face: "Bronze Dark",
                brush: "Skin Highlight",
                ..DEER
            });
            make.antlers(poll, 0.4, 1.1, season);
        }
        "pronghorn" => {
            let poll = make.four_legged(&Build {
                long: 1.05,
                withers: 0.9,
                rump: 0.93,
                neck: (0.22, 0.34),
                coat: "Skin Mid",
                rear: "Ivory",
                sock: "Ivory",
                face: "Skin Mid",
                muzzle: "Warm Black",
                ..DEER
            });
            let high = match season {
                Season::Autumn | Season::Winter => 0.3,
                _ => 0.1,
            };
            let foot = poll + Vec3::X * 0.05;
            let horn = Vec3::new(0.05, high, -high * 0.2);
            make.pair(foot, foot + horn, 0.03, "Warm Black", 0.8);
        }
        id @ ("wild_ox" | "ox") => {
            let coat = if id == "ox" {
                "Skin Mid"
            } else {
                "Bronze Dark"
            };
            let poll = make.four_legged(&Build {
                long: 1.9,
                withers: 1.45,
                rump: 1.42,
                wide: 0.38,
                deep: 0.78,
                waist: 0.95,
                neck: (0.42, 0.02),
                nape: 0.72,
                head: (0.52, 0.18),
                leg: 0.085,
                ears: 0.18,
                tail: (0.75, 0.95),
                coat,
                rear: coat,
                sock: coat,
                face: coat,
                muzzle: "Warm Black",
                brush: "Warm Black",
            });
            let foot = poll + Vec3::X * 0.12;
            let bend = foot + Vec3::new(0.3, 0.06, 0.0);
            make.pair(foot, bend, 0.05, "Skin Highlight", 0.8);
            make.pair(
                bend,
                bend + Vec3::new(0.08, 0.26, -0.08),
                0.04,
                "Skin Highlight",
                0.8,
            );
        }
        "horse" => {
            let poll = make.four_legged(&Build {
                long: 1.6,
                withers: 1.55,
                rump: 1.55,
                wide: 0.28,
                deep: 0.62,
                waist: 0.88,
                neck: (0.46, 0.55),
                nape: 0.55,
                head: (0.55, 0.13),
                leg: 0.065,
                ears: 0.13,
                tail: (0.85, 0.9),
                sock: "Bronze Dark",
                muzzle: "Warm Black",
                brush: "Warm Black",
                ..DEER
            });
            let mane = poll + Vec3::new(0.0, 0.0, 0.08);
            make.spike(mane, Vec3::new(0.0, 1.55, -0.5), 0.1, "Warm Black", 0.5);
        }
        "white_mammoth" => make.mammoth(),
        "sheep" => {
            make.four_legged(&Build {
                long: 1.0,
                withers: 0.78,
                rump: 0.78,
                wide: 0.28,
                deep: 0.54,
                waist: 1.0,
                neck: (0.2, 0.06),
                nape: 0.6,
                head: (0.28, 0.09),
                leg: 0.035,
                ears: 0.12,
                tail: (0.15, 0.8),
                coat: "Cloudy Pupil",
                rear: "Cloudy Pupil",
                sock: "Warm Black",
                face: "Charcoal",
                muzzle: "Warm Black",
                brush: "Cloudy Pupil",
            });
        }
        "goat" => {
            let poll = make.four_legged(&Build {
                long: 0.95,
                withers: 0.76,
                rump: 0.78,
                deep: 0.4,
                waist: 1.0,
                neck: (0.18, 0.24),
                head: (0.28, 0.08),
                leg: 0.035,
                tail: (0.12, 0.0),
                coat: "Pale Silver",
                rear: "Straw Mid",
                sock: "Straw Mid",
                face: "Pale Silver",
                brush: "Straw Mid",
                ..DEER
            });
            let foot = poll + Vec3::X * 0.03;
            make.pair(
                foot,
                foot + Vec3::new(0.08, 0.2, 0.16),
                0.03,
                "Hair Mid",
                0.8,
            );
        }
        "wolf" => {
            make.four_legged(&WOLF);
        }
        "coyote" => {
            make.four_legged(&Build {
                long: 0.85,
                withers: 0.62,
                rump: 0.6,
                wide: 0.12,
                deep: 0.27,
                neck: (0.2, 0.16),
                head: (0.3, 0.08),
                leg: 0.032,
                ears: 0.14,
                tail: (0.4, 0.7),
                coat: "Sun Stone",
                rear: "Sandstone",
                sock: "Lamp Gold",
                face: "Lamp Gold",
                brush: "Sandstone",
                ..WOLF
            });
        }
        "fox" => {
            make.four_legged(&Build {
                long: 0.6,
                withers: 0.4,
                rump: 0.4,
                wide: 0.09,
                deep: 0.19,
                neck: (0.14, 0.1),
                head: (0.24, 0.065),
                leg: 0.022,
                ears: 0.11,
                tail: (0.4, 0.25),
                coat: "Sunset Mid",
                rear: "Sunset Mid",
                sock: "Warm Black",
                face: "Sunset Mid",
                muzzle: "Ivory",
                brush: "Sunset Gold",
                ..WOLF
            });
        }
        id @ ("lion" | "mirasyn") => {
            let slim = id == "mirasyn";
            make.four_legged(&Build {
                long: if slim { 1.15 } else { 1.3 },
                withers: if slim { 0.85 } else { 0.82 },
                rump: if slim { 0.8 } else { 0.86 },
                wide: if slim { 0.14 } else { 0.2 },
                deep: if slim { 0.32 } else { 0.4 },
                waist: if slim { 0.6 } else { 0.8 },
                neck: (0.22, 0.12),
                head: if slim { (0.22, 0.1) } else { (0.28, 0.13) },
                leg: if slim { 0.04 } else { 0.06 },
                ears: 0.07,
                tail: (0.75, 0.55),
                coat: if slim { "Lamp Gold" } else { "Ornament Gold" },
                rear: if slim { "Lamp Gold" } else { "Ornament Gold" },
                sock: "Ornament Gold",
                face: if slim { "Ornament Gold" } else { "Lamp Gold" },
                muzzle: if slim { "Warm Black" } else { "Ivory" },
                brush: if slim { "Warm Black" } else { "Antique Bronze" },
                ..WOLF
            });
        }
        id @ ("bear" | "sabre_bear") => {
            let sabre = id == "sabre_bear";
            let size = if sabre { 1.4 } else { 1.0 };
            let coat = if sabre { "Hair Mid" } else { "Bronze Dark" };
            make.four_legged(&Build {
                long: 1.5 * size,
                withers: 1.05 * size,
                rump: 0.98 * size,
                wide: 0.36 * size,
                deep: 0.66 * size,
                waist: 1.0,
                neck: (0.26 * size, 0.0),
                nape: 0.75,
                head: (0.44 * size, 0.17 * size),
                leg: 0.1 * size,
                ears: 0.1 * size,
                tail: (0.1, 0.5),
                coat,
                rear: coat,
                sock: if sabre { "Silver Mid" } else { "Warm Black" },
                face: coat,
                muzzle: if sabre {
                    "Silver Mid"
                } else {
                    "Antique Bronze"
                },
                brush: coat,
            });
            if sabre {
                let jaw = Vec3::new(0.08, 1.15, -1.62);
                make.pair(jaw, jaw + Vec3::new(0.0, -0.36, 0.05), 0.045, "Ivory", 1.0);
            }
        }
        // The small ones are drawn half as large again as in life, or one
        // would not make them out on this canvas.
        "rabbit" => {
            make.small(0.62, 0.18, "Sandstone", "Sun Stone", "Ivory");
        }
        "jackalope" => {
            let poll = make.small(0.8, 0.28, "Antique Bronze", "Sandstone", "Ivory");
            make.antlers(poll, 0.13, 0.36, season);
        }
        "squirrel" => {
            make.small(0.36, 0.04, "Fireweed Mid", "Ivory", "Fireweed Mid");
            let rump = Vec3::new(0.0, 0.08, 0.15);
            make.spike(
                rump,
                rump + Vec3::new(0.0, 0.3, 0.14),
                0.07,
                "Fireweed Mid",
                0.0,
            );
        }
        "mole_squirrel" => {
            make.small(0.36, 0.03, "Granite Lit", "Lime Lit", "Granite Mid");
        }
        "turtle" => make.turtle(),
        "snake" => make.snake(),
        "red_falcon" => make.perched(0.5, "Cloak Mid", "Skin Light"),
        _ if def.spirit.is_some() => return None,
        // A species with no shape of its own yet.
        _ => match def.family {
            Family::Bird => make.perched(0.4, "Charcoal", "Charcoal"),
            Family::SmallGame => {
                make.small(0.4, 0.08, "Sandstone", "Sun Stone", "Sandstone");
            }
            Family::Predator | Family::SmallPredator => {
                make.four_legged(&WOLF);
            }
            _ => {
                make.four_legged(&DEER);
            }
        },
    }
    Some(maker.shape)
}

impl Maker<'_> {
    fn mammoth(&mut self) {
        let (coat, shade) = ("Cloudy Pupil", "Hair Mid");
        self.body(
            8,
            &[
                ring(1.9, 1.9, 0.4, 0.6),
                ring(1.4, 2.05, 0.85, 1.0),
                ring(0.2, 2.25, 0.95, 1.05),
                ring(-0.9, 2.55, 0.9, 1.15),
                ring(-1.5, 2.6, 0.5, 0.8),
            ],
            &[shade, coat],
        );
        self.body(
            7,
            &[
                ring(-1.2, 2.8, 0.55, 0.7),
                ring(-1.8, 3.0, 0.58, 0.75).nods(0.2),
                ring(-2.25, 2.5, 0.35, 0.5).nods(0.2),
            ],
            &[coat],
        );
        let brow = Vec3::new(0.0, 2.3, -2.2);
        let bend = Vec3::new(0.0, 0.9, -2.45);
        self.spike(bend, brow, 0.2, shade, 0.1);
        self.spike(bend, Vec3::new(0.0, 0.35, -2.15), 0.18, shade, 0.1);
        let tusk = Vec3::new(0.28, 2.0, -2.2);
        let low = tusk + Vec3::new(0.3, -0.9, -0.6);
        self.pair(low, tusk, 0.1, "Ivory", 0.1);
        self.pair(low, low + Vec3::new(-0.15, 0.35, -0.7), 0.1, "Ivory", 0.1);
        self.pair(
            Vec3::new(0.5, 3.0, -1.6),
            Vec3::new(0.85, 2.5, -1.45),
            0.2,
            shade,
            0.1,
        );
        let dock = Vec3::new(0.0, 2.3, 1.9);
        self.spike(dock, dock + Vec3::new(0.0, -1.0, 0.15), 0.08, shade, 0.0);
        self.legs(0.5, -0.9, 1.25, 1.35, 0.21, [coat, shade]);
        self.shape.dip = Vec3::new(0.0, -0.4, 0.0);
        (self.shape.middle, self.shape.girth) = (2.2, 0.95);
    }

    fn turtle(&mut self) {
        self.body(
            8,
            &[
                ring(0.17, 0.05, 0.03, 0.02),
                ring(0.1, 0.07, 0.12, 0.07),
                ring(-0.06, 0.08, 0.13, 0.08),
                ring(-0.16, 0.05, 0.05, 0.03),
            ],
            &["Grass Shade", "Grass Mid"],
        );
        self.body(
            4,
            &[
                ring(-0.14, 0.06, 0.025, 0.025).nods(0.5),
                ring(-0.24, 0.07, 0.022, 0.02).nods(1.0),
            ],
            &["Grass Lit"],
        );
        self.legs(0.1, -0.09, 0.09, 0.05, 0.02, ["Grass Lit"; 2]);
        self.shape.dip = Vec3::new(0.0, -0.03, 0.0);
        (self.shape.middle, self.shape.girth) = (0.07, 0.12);
    }

    fn snake(&mut self) {
        let bends = 9;
        let bend = |i: usize| {
            let along = i as f32 / bends as f32;
            Vec3::new((along * TAU * 1.4).sin() * 0.09, 0.0, 0.45 - along * 0.9)
        };
        for i in 0..bends {
            let (from, to) = (bend(i), bend(i + 1));
            let colour = ["Sun Stone", "Canyon Shade"][i % 2];
            let thick = 0.012 + 0.014 * (i as f32 / bends as f32 * PI).sin();
            let first = self.shape.corners.len();
            self.body(
                4,
                &[
                    ring(from.z, thick, thick, thick),
                    ring(to.z, thick, thick, thick),
                ],
                &[colour],
            );
            // The rings are square to the snake's length: slide each to its
            // place across it.
            for (n, corner) in self.shape.corners[first..].iter_mut().enumerate() {
                corner.at.x += if n < 4 { from.x } else { to.x };
            }
        }
        let feet = self.shape.corners.iter().map(|c| c.at.y);
        let lowest = feet.fold(f32::MAX, f32::min);
        for corner in &mut self.shape.corners {
            corner.at.y -= lowest;
        }
        (self.shape.middle, self.shape.girth) = (0.02, 0.02);
    }
}

/// Many animals in one mesh.
#[derive(Clone, Debug, Default)]
pub struct Drove {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colours: Vec<[f32; 4]>,
    triangles: Vec<u32>,
}

impl Drove {
    /// Adds `shape` standing at `at`, turned by `turn`, `scale` times its
    /// size, holding itself as `pose` says, as surface `id`.
    pub fn add(&mut self, shape: &Shape, at: Vec3, turn: Quat, scale: f32, pose: Pose, id: u16) {
        let first = self.positions.len() as u32;
        let stride = pose.gait.sin() * shape.stride * pose.going;
        let id = f32::from(id);
        for corner in &shape.corners {
            let mut place = corner.at + shape.dip * (corner.nod * pose.feeding);
            place.z += stride * corner.swing;
            self.positions
                .push((at + turn * (place * scale)).to_array());
            self.normals.push((turn * corner.normal).to_array());
            let [ramp, step, _, flags] = corner.colour;
            self.colours.push([ramp, step, id, flags]);
        }
        let corners = shape.triangles.iter().map(|corner| corner + first);
        self.triangles.extend(corners);
    }

    /// Adds one triangle of `colour` facing `normal`.
    pub fn flat(&mut self, corners: [Vec3; 3], normal: Vec3, colour: [f32; 4]) {
        let first = self.positions.len() as u32;
        self.positions
            .extend(corners.map(|corner| corner.to_array()));
        self.normals.extend([normal.to_array(); 3]);
        self.colours.extend([colour; 3]);
        self.triangles.extend([first, first + 1, first + 2]);
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// How many corners it has.
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    /// The mesh to draw.
    pub fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colours)
        .with_inserted_indices(Indices::U32(self.triangles))
    }
}

impl Shape {
    /// The mesh of one animal standing still.
    pub fn mesh(&self) -> Mesh {
        let mut one = Drove::default();
        let pose = Pose::default();
        one.add(
            self,
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            pose,
            SURFACE_ID_OBJECT_BASE,
        );
        one.mesh()
    }

    /// The same animal in a few faces, for far off: a body and a head, down to
    /// the ground, in the coat's colour.
    pub fn from_afar(&self) -> Shape {
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        for corner in &self.corners {
            (low, high) = (low.min(corner.at), high.max(corner.at));
        }
        let coat = |z: f32| {
            // The mane and the head are what one sees of the fore end.
            let fore = z < low.z * 0.5;
            let near = |c: &&Corner| c.swing == 0.0 && (fore || c.nod == 0.0);
            let far = |c: &&Corner| (c.at - Vec3::new(self.girth, self.middle, z)).length();
            let corners = self.corners.iter().filter(near);
            corners
                .min_by(|a, b| far(a).total_cmp(&far(b)))
                .map_or([0.0; 4], |c| c.colour)
        };
        let mut shape = Shape {
            middle: self.middle,
            girth: self.girth,
            ..Shape::default()
        };
        let top = self.middle + (high.y - self.middle).min(self.middle * 0.62);
        let (w, belly) = (self.girth, self.middle * 0.55);
        let neck = low.z * 0.55;
        // The rump, the back and the forehand, then the head.
        let sections = [
            (high.z * 0.9, belly, top * 0.95, w * 0.8),
            (0.0, belly, top * 0.96, w),
            (neck, belly * 0.8, top, w * 0.9),
            (low.z, self.middle * 0.7, top * 0.85, w * 0.4),
        ];
        for pair in sections.windows(2) {
            let colour = coat((pair[0].0 + pair[1].0) / 2.0);
            let first = shape.corners.len() as u32;
            for &(z, under, over, w) in pair {
                for (x, y) in [(-w, under), (-w * 0.6, over), (w * 0.6, over), (w, under)] {
                    let normal = Vec3::new(x, if y == over { w * 1.2 } else { 0.0 }, 0.0);
                    shape.corners.push(Corner {
                        at: Vec3::new(x, y, z),
                        normal: normal.normalize_or(Vec3::Y),
                        colour,
                        swing: 0.0,
                        nod: 0.0,
                    });
                }
            }
            for side in 0..3 {
                let (a, b) = (first + side, first + side + 1);
                shape.triangles.extend([a, b, b + 4, a, b + 4, a + 4]);
            }
        }
        // Two slabs for the legs, so that light shows under the belly.
        for z in [neck * 0.9, high.z * 0.7] {
            let colour = coat(z);
            let first = shape.corners.len() as u32;
            for (x, y) in [
                (-w * 0.7, 0.0),
                (-w * 0.7, belly),
                (w * 0.7, belly),
                (w * 0.7, 0.0),
            ] {
                for off in [-1.0, 1.0] {
                    shape.corners.push(Corner {
                        at: Vec3::new(x, y, z + off * w * 0.3),
                        normal: Vec3::X * x.signum(),
                        colour,
                        swing: 0.0,
                        nod: 0.0,
                    });
                }
            }
            for side in [0, 4] {
                let a = first + side;
                shape.triangles.extend([a, a + 1, a + 3, a, a + 3, a + 2]);
            }
        }
        shape
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::primitives::MeshAabb;
    use varif_core::mob::mobs;

    /// Every animal has a shape of its own that stands on the ground, sized
    /// against the others as in life, whatever the season, and so has the
    /// one drawn far off.
    #[test]
    fn every_animal_stands_on_its_feet_at_its_own_size() {
        let palette = Palette::bundled();
        let size = |mesh: Mesh| {
            let hull = mesh.get_aabb().unwrap();
            (hull.center.y - hull.half_extents.y, hull.half_extents * 2.0)
        };
        let mut long = std::collections::BTreeMap::new();
        for def in mobs().values().filter(|def| def.spirit.is_none()) {
            for season in Season::ALL {
                let shape = shape_of(def, &palette, season).unwrap();
                let (feet, hull) = size(shape.mesh());
                assert!(feet.abs() < 1e-3, "{}: {feet}", def.name);
                let (feet, far) = size(shape.from_afar().mesh());
                assert!(feet.abs() < 1e-3, "{} far off: {feet}", def.name);
                assert!(far.z > hull.z * 0.5 && far.z < hull.z * 1.1, "{}", def.name);
                long.insert(def.id.to_string(), hull.z);
            }
        }
        let order = [
            "white_mammoth",
            "bison",
            "elk",
            "deer",
            "fox",
            "jackalope",
            "rabbit",
            "squirrel",
        ];
        for pair in order.windows(2) {
            assert!(long[pair[0]] > long[pair[1]], "{pair:?}: {long:?}");
        }
    }

    /// Antlers are shed in spring and full again by autumn.
    #[test]
    fn antlers_follow_the_season() {
        let palette = Palette::bundled();
        for id in ["jackalope", "deer", "elk"] {
            let def = varif_core::mob(&varif_core::MobId::new(id)).unwrap();
            let high = |season| {
                let mesh = shape_of(def, &palette, season).unwrap().mesh();
                mesh.get_aabb().unwrap().half_extents.y
            };
            assert!(high(Season::Winter) > high(Season::Spring), "{id}");
            assert_eq!(high(Season::Autumn), high(Season::Winter), "{id}");
        }
    }
}
