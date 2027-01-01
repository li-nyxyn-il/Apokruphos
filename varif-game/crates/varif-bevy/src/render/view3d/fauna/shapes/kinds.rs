//! Which shape each creature gets, by its kind.

use super::*;

/// The shape of `def` in `season`, or `None` for a spirit, which has no body.
pub fn shape_of(def: &MobDef, palette: &Palette, season: Season) -> Option<Shape> {
    let mut maker = Maker {
        palette,
        shape: Shape::default(),
    };
    let make = &mut maker;
    let id = def.id.as_str();
    if make.hoofed(id, season) || make.hunters(id) || make.small_game(id, season) {
        return Some(maker.shape);
    }
    match id {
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
    /// The hoofed beasts, wild and tame. Whether `id` is one of them.
    fn hoofed(&mut self, id: &str, season: Season) -> bool {
        match id {
            "bison" => self.bison(),
            "deer" => {
                let poll = self.four_legged(&DEER);
                self.antlers(poll, 0.22, 0.5, season);
            }
            "elk" => {
                let poll = self.four_legged(&Build {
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
                self.antlers(poll, 0.4, 1.1, season);
            }
            "pronghorn" => {
                let poll = self.four_legged(&Build {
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
                self.pair(foot, foot + horn, 0.03, "Warm Black", 0.8);
            }
            id @ ("wild_ox" | "ox") => {
                let coat = if id == "ox" {
                    "Skin Mid"
                } else {
                    "Bronze Dark"
                };
                let poll = self.four_legged(&Build {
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
                self.pair(foot, bend, 0.05, "Skin Highlight", 0.8);
                self.pair(
                    bend,
                    bend + Vec3::new(0.08, 0.26, -0.08),
                    0.04,
                    "Skin Highlight",
                    0.8,
                );
            }
            "horse" => {
                let poll = self.four_legged(&Build {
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
                self.spike(mane, Vec3::new(0.0, 1.55, -0.5), 0.1, "Warm Black", 0.5);
            }
            "white_mammoth" => self.mammoth(),
            "sheep" => {
                self.four_legged(&Build {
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
                let poll = self.four_legged(&Build {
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
                self.pair(
                    foot,
                    foot + Vec3::new(0.08, 0.2, 0.16),
                    0.03,
                    "Hair Mid",
                    0.8,
                );
            }
            _ => return false,
        }
        true
    }

    /// The hunters: dogs, cats and bears. Whether `id` is one of them.
    fn hunters(&mut self, id: &str) -> bool {
        match id {
            "wolf" => {
                self.four_legged(&WOLF);
            }
            "coyote" => {
                self.four_legged(&Build {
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
                self.four_legged(&Build {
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
                self.four_legged(&Build {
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
                self.four_legged(&Build {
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
                    self.pair(jaw, jaw + Vec3::new(0.0, -0.36, 0.05), 0.045, "Ivory", 1.0);
                }
            }
            // The small ones are drawn half as large again as in life, or one
            // would not make them out on this canvas.
            _ => return false,
        }
        true
    }

    /// The small game. Whether `id` is one of them.
    fn small_game(&mut self, id: &str, season: Season) -> bool {
        match id {
            "rabbit" => {
                self.small(0.62, 0.18, "Sandstone", "Sun Stone", "Ivory");
            }
            "jackalope" => {
                let poll = self.small(0.8, 0.28, "Antique Bronze", "Sandstone", "Ivory");
                self.antlers(poll, 0.13, 0.36, season);
            }
            "squirrel" => {
                self.small(0.36, 0.04, "Fireweed Mid", "Ivory", "Fireweed Mid");
                let rump = Vec3::new(0.0, 0.08, 0.15);
                self.spike(
                    rump,
                    rump + Vec3::new(0.0, 0.3, 0.14),
                    0.07,
                    "Fireweed Mid",
                    0.0,
                );
            }
            "mole_squirrel" => {
                self.small(0.36, 0.03, "Granite Lit", "Lime Lit", "Granite Mid");
            }
            _ => return false,
        }
        true
    }
}
