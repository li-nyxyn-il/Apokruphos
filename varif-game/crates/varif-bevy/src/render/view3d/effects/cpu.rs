//! The CPU reference that matches effects.wesl.

use super::*;

/// What an effect pixel was made from.
pub mod source {
    pub const SKY: u8 = 1;
    pub const HAZE: u8 = 2;
    pub const SUN: u8 = 4;
    pub const FIRE: u8 = 8;
    pub const STAR: u8 = 16;
    pub const SMOKE: u8 = 32;
    pub const MOON: u8 = 64;
    pub const CLOUD: u8 = 128;
}

/// A colour from 8-bit sRGB to linear.
pub fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A colour from linear to 8-bit sRGB.
pub fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

pub(super) fn hash_u32(mut v: u32) -> u32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb_352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846c_a68b);
    v ^= v >> 16;
    v
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(super) fn max3(c: Vec3) -> f32 {
    c.max_element()
}

pub(super) fn fit_range(c: Vec3) -> Vec3 {
    c / max3(c).max(1.0)
}

pub(super) fn posterise(a: f32) -> f32 {
    (a.clamp(0.0, 1.0) * ALPHA_STEPS).round() / ALPHA_STEPS
}

/// A ray through one pixel: from the camera, and how far along it the
/// surface is ([`NO_SURFACE`] for sky).
#[derive(Clone, Copy, Debug)]
pub struct PixelRay {
    pub origin: Vec3,
    pub dir: Vec3,
    pub surface: f32,
}

/// One frame's surface buffers after the outline pass, for the CPU
/// composite: sRGB pixels, ids and the depth (Bevy's reverse-Z NDC).
#[derive(Clone, Debug)]
pub struct CompositeInput {
    pub width: u32,
    pub height: u32,
    pub surface: Vec<[u8; 3]>,
    pub id: Vec<u16>,
    pub depth: Vec<f32>,
    /// The STARS target, linear
    /// ([`super::super::star_pass::StarsUniform::draw`]).
    pub stars: Vec<Vec4>,
    /// The VEIL target, half as wide and as high
    /// ([`super::super::volumes`]).
    pub veil: Vec<Vec4>,
}

/// One composited pixel: its sRGB colour, whether any effect covered it,
/// and what it was made from ([`source`] bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompositePixel {
    pub rgb: [u8; 3],
    pub covered: bool,
    pub sources: u8,
}

/// `effects.wesl` on the CPU.
pub struct EffectsCpu {
    pub(super) ramps: Vec<Vec<Vec3>>,
    pub(super) uniform: EffectsUniform,
}

impl EffectsCpu {
    pub fn new(palette: &Palette, uniform: EffectsUniform) -> EffectsCpu {
        let ramps = palette
            .ramps
            .ramps
            .iter()
            .map(|ramp| {
                ramp.steps
                    .iter()
                    .map(|&i| {
                        let [r, g, b] = palette.swatches[usize::from(i)].rgb;
                        Vec3::new(srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b))
                    })
                    .collect()
            })
            .collect();
        EffectsCpu { ramps, uniform }
    }

    /// The colour at `pos` along ramp `row`, as `ramp_colour` in the shader.
    pub fn ramp_colour(&self, row: u32, pos: f32) -> Vec3 {
        let ramp = &self.ramps[row as usize];
        let steps = ramp.len().max(1);
        let x = pos.clamp(0.0, 1.0) * (steps - 1) as f32;
        let i = x.floor() as usize;
        let j = (i + 1).min(steps - 1);
        ramp[i].lerp(ramp[j], x - i as f32)
    }

    fn sun_colour(&self) -> Vec3 {
        self.ramp_colour(self.uniform.sun_row, self.uniform.sun_pos)
    }

    /// The sky `base` along `dir` with `star`, its pixel of the STARS target,
    /// over it, and whether there is one.
    pub fn stars_over(&self, base: Vec3, star: Vec4, dir: Vec3) -> (Vec3, bool) {
        let u = &self.uniform;
        if u.star_show <= 0.0 || self.on_moon(dir) {
            return (base, false);
        }
        let cover = star.w * u.star_show;
        (base.lerp(star.truncate(), cover), cover > 0.0)
    }

    /// How much of a full moon's halo is seen at `at`, beside the disc, as
    /// `moon_halo_share` in the shader.
    pub(super) fn moon_halo_share(at: Vec2, edge: f32) -> f32 {
        let (mut lit, mut whole) = (0.0, 0.0);
        for i in 0..MOON_GLOW_CHORDS {
            let y = (2.0 * i as f32 + 1.0) / MOON_GLOW_CHORDS as f32 - 1.0;
            let half_chord = (1.0 - y * y).sqrt();
            let off = (at.y - y) * (at.y - y) + MOON_GLOW_SOFTNESS * MOON_GLOW_SOFTNESS;
            let sum = |end: f32| {
                let end = end - at.x;
                end / (off * (end * end + off).sqrt())
            };
            lit += sum(half_chord) - sum(edge * half_chord);
            whole += sum(half_chord) - sum(-half_chord);
        }
        let share = (lit / whole).clamp(0.0, 1.0);
        share * share * (3.0 - 2.0 * share)
    }

    /// The sky `base` along `dir` with the moon over it, and whether the
    /// moon or its halo is there.
    fn moon_over(&self, base: Vec3, dir: Vec3) -> (Vec3, bool) {
        let u = &self.uniform;
        let (moon, show) = (u.moon_dir.truncate(), u.moon_dir.w);
        let sun = u.sun_dir.truncate();
        let radius = MOON_RADIUS_DEGREES.to_radians();
        let reach = MOON_GLOW_DEGREES.to_radians();
        let away = dir.dot(moon).clamp(-1.0, 1.0).acos();
        if show <= 0.0 || away >= reach {
            return (base, false);
        }
        let to_sun = moon.dot(sun).clamp(-1.0, 1.0);
        let across = (dir - moon * dir.dot(moon)) / radius.sin();
        let sunward = sun - moon * to_sun;
        if away >= radius {
            let x = across.dot(sunward) / sunward.length().max(1e-4);
            let y = (across.dot(across) - x * x).max(0.0).sqrt();
            let fall = 1.0 - (away - radius) / (reach - radius);
            let share = Self::moon_halo_share(Vec2::new(x, y), to_sun);
            let glow = fall * fall * u.moon_halo.w * share;
            let lit = base.lerp(u.moon_halo.truncate(), glow * show);
            return (lit, glow > 0.0);
        }
        let out = (1.0 - across.dot(across)).max(0.0).sqrt();
        let side = across.dot(sunward);
        let light = side - out * to_sun;
        if light <= 0.0 {
            return (
                base.lerp(u.moon_shadow.truncate(), u.star_show),
                u.star_show > 0.0,
            );
        }
        let step = MOON_STEPS.iter().filter(|&&edge| light < edge).count();
        (base.lerp(u.moon_face[step].truncate(), show), true)
    }

    fn on_moon(&self, dir: Vec3) -> bool {
        dir.dot(self.uniform.moon_dir.truncate()) > MOON_RADIUS_DEGREES.to_radians().cos()
    }

    /// The sky `base` at pixel `(x, y)`, seen along `dir`, with the moon's
    /// rim over it: the disc's pixels with one beside them off it.
    fn moon_rim_over(&self, base: Vec3, [x, y]: [i32; 2], size: [u32; 2], dir: Vec3) -> Vec3 {
        let u = &self.uniform;
        if u.moon_rim.w < 0.5 || !self.on_moon(dir) {
            return base;
        }
        let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        let inside = beside
            .iter()
            .all(|(dx, dy)| self.on_moon(self.pixel_dir([x + dx, y + dy], size)));
        if inside {
            return base;
        }
        base.lerp(u.moon_rim.truncate(), u.moon_dir.w)
    }

    fn linear_distance(&self, ndc_depth: f32) -> f32 {
        if ndc_depth <= 1e-7 {
            return NO_SURFACE;
        }
        let v = self.uniform.view_from_clip * Vec4::new(0.0, 0.0, ndc_depth, 1.0);
        if v.w.abs() <= 1e-7 {
            return NO_SURFACE;
        }
        (-v.z / v.w).max(0.0)
    }

    fn view_dir(&self, [x, y]: [i32; 2], [width, height]: [u32; 2]) -> Vec3 {
        let uv = (Vec2::new(x as f32, y as f32) + 0.5) / Vec2::new(width as f32, height as f32);
        let ndc = Vec2::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let near = self.uniform.view_from_clip * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        (near.truncate() / near.w).normalize()
    }

    /// Where pixel `at` of a target of `size` looks.
    fn pixel_dir(&self, at: [i32; 2], size: [u32; 2]) -> Vec3 {
        (self.uniform.world_from_view * self.view_dir(at, size).extend(0.0))
            .truncate()
            .normalize()
    }

    /// The ray through pixel `(x, y)` of a `width × height` target.
    pub fn pixel_ray(&self, x: u32, y: u32, width: u32, height: u32, depth: f32) -> PixelRay {
        let view_dir = self.view_dir([x as i32, y as i32], [width, height]);
        let dir = self.pixel_dir([x as i32, y as i32], [width, height]);
        let origin = self.uniform.world_from_view.w_axis.truncate();
        let z = self.linear_distance(depth);
        let surface = if z < NO_SURFACE {
            z / (-view_dir.z).max(1e-4)
        } else {
            NO_SURFACE
        };
        PixelRay {
            origin,
            dir,
            surface,
        }
    }

    fn box_span(ray: &PixelRay, lo: Vec3, hi: Vec3) -> (f32, f32) {
        let safe = Vec3::select(
            ray.dir.abs().cmplt(Vec3::splat(1e-6)),
            Vec3::splat(1e-6),
            ray.dir,
        );
        let inv = 1.0 / safe;
        let a = (lo - ray.origin) * inv;
        let b = (hi - ray.origin) * inv;
        let near = a.min(b);
        let far = a.max(b);
        (
            near.max_element().max(0.0),
            far.min_element().min(ray.surface),
        )
    }

    fn fire_noise(&self, cell: IVec3) -> f32 {
        let h = hash_u32(
            (cell.x as u32).wrapping_mul(73_856_093)
                ^ (cell.y as u32).wrapping_mul(19_349_663)
                ^ (cell.z as u32).wrapping_mul(83_492_791)
                ^ self.uniform.time_step.wrapping_mul(2_654_435_761),
        );
        (h & 1023) as f32 / 1023.0
    }

    fn fire_over(&self, ray: &PixelRay, k: usize) -> Vec4 {
        let u = &self.uniform;
        let base = u.fires[k].truncate();
        let radius = u.fires[k].w;
        let height = u.fire_heights[k];
        let half = Vec3::new(radius, height * 0.5, radius);
        let centre = base + Vec3::new(0.0, height * 0.5, 0.0);
        let o = (ray.origin - centre) / half;
        let d = ray.dir / half;
        let a = d.dot(d);
        let b = o.dot(d);
        let c = o.dot(o) - 1.0;
        let disc = b * b - a * c;
        if disc <= 0.0 {
            return Vec4::ZERO;
        }
        let root = disc.sqrt();
        let t0 = ((-b - root) / a).max(0.0);
        let t1 = ((-b + root) / a).min(ray.surface);
        if t1 <= t0 {
            return Vec4::ZERO;
        }
        let dt = (t1 - t0) / MARCH_STEPS as f32;
        let (mut glow, mut hottest) = (0.0_f32, 0.0_f32);
        for i in 0..MARCH_STEPS {
            let p = ray.origin + ray.dir * (t0 + (i as f32 + 0.5) * dt);
            let q = (p - centre) / half;
            let core = (1.0 - q.dot(q)).max(0.0) * (1.0 - 0.5 * (q.y * 0.5 + 0.5));
            let cell = ((p - base) * FIRE_GRID).floor().as_ivec3();
            let heat = (core * 1.6 - self.fire_noise(cell) * 0.6).max(0.0);
            glow += heat * dt;
            hottest = hottest.max(heat);
        }
        let alpha = posterise(1.0 - (-glow * FIRE_DENSITY).exp());
        if alpha <= 0.0 {
            return Vec4::ZERO;
        }
        let colour = self.ramp_colour(u.torch_row, hottest.clamp(0.0, 1.0));
        let intensity = 1.0 + FIRE_GLOW * hottest.clamp(0.0, 1.0);
        (colour * intensity * alpha).extend(alpha)
    }

    fn smoke_noise(&self, cell: IVec3, k: usize) -> f32 {
        let h = hash_u32(
            (cell.x as u32).wrapping_mul(73_856_093)
                ^ (cell.y as u32).wrapping_mul(19_349_663)
                ^ (cell.z as u32).wrapping_mul(83_492_791)
                ^ (k as u32).wrapping_mul(2_246_822_519),
        );
        (h & 1023) as f32 / 1023.0
    }

    fn smoke_over(&self, ray: &PixelRay, k: usize) -> Vec4 {
        let u = &self.uniform;
        let base = u.smokes[k].truncate();
        let lean = u.smoke_lean.truncate();
        let height = u.smoke_lean.w;
        let reach = SMOKE_RADIUS + SMOKE_SPREAD * height;
        let top = base + lean * height;
        let lo = Vec3::new(base.x.min(top.x) - reach, base.y, base.z.min(top.z) - reach);
        let hi = Vec3::new(
            base.x.max(top.x) + reach,
            base.y + height,
            base.z.max(top.z) + reach,
        );
        let (t0, t1) = Self::box_span(ray, lo, hi);
        if t1 <= t0 {
            return Vec4::ZERO;
        }
        let rise = u.time_step as f32 * SMOKE_RISE_PER_STEP;
        let dt = (t1 - t0) / MARCH_STEPS as f32;
        let mut depth = 0.0;
        for i in 0..MARCH_STEPS {
            let p = ray.origin + ray.dir * (t0 + (i as f32 + 0.5) * dt);
            let h = (p.y - base.y).clamp(0.0, height);
            let centre = base + lean * h;
            let across = Vec2::new(p.x - centre.x, p.z - centre.z);
            let r = SMOKE_RADIUS + SMOKE_SPREAD * h;
            let core = (1.0 - across.dot(across) / (r * r)).max(0.0) * (1.0 - h / height);
            let cell = (Vec3::new(across.x, h - rise, across.y) * SMOKE_GRID)
                .floor()
                .as_ivec3();
            depth += (core * 1.5 - self.smoke_noise(cell, k) * 0.7).max(0.0) * dt;
        }
        let alpha = posterise(1.0 - (-depth * SMOKE_DENSITY).exp());
        if alpha <= 0.0 {
            return Vec4::ZERO;
        }
        let colour = (u.fog_colour.truncate() * SMOKE_SHADE)
            .lerp(self.sun_colour(), FOG_SUN_TINT * u.fog_colour.w);
        (colour * alpha).extend(alpha)
    }

    /// How much is seen of something `far` along a ray through the air of
    /// `veil`.
    fn seen_through(veil: Vec4, far: f32) -> f32 {
        if veil.y <= 0.0 {
            return 1.0;
        }
        let middle = veil.z / veil.y * 1_000.0;
        1.0 - veil.y * (far / (2.0 * middle)).clamp(0.0, 1.0)
    }

    /// One EFFECTS texel through the air of `veil`, premultiplied, with its
    /// [`source`] bits.
    pub fn effects_pixel(&self, ray: &PixelRay, veil: Vec4) -> (Vec4, u8) {
        let u = &self.uniform;
        let over = |front: Vec4, back: Vec4| front + back * (1.0 - front.w);
        let (mut out, mut sources) = (Vec4::ZERO, 0);
        let mut nearest = NO_SURFACE;
        let mut near = |at: Vec4| {
            nearest = nearest.min((at.truncate() - ray.origin).dot(ray.dir).max(0.0));
        };
        for (k, spot) in u.fires.iter().enumerate().take(u.fire_count as usize) {
            near(*spot);
            let fire = self.fire_over(ray, k);
            if fire.w > 0.0 {
                sources |= source::FIRE;
                out = over(out, fire);
            }
        }
        for (k, top) in u.smokes.iter().enumerate().take(u.smoke_count as usize) {
            near(*top);
            let smoke = self.smoke_over(ray, k);
            if smoke.w > 0.0 {
                sources |= source::SMOKE | source::HAZE | source::SUN;
                out = over(out, smoke);
            }
        }
        (out * Self::seen_through(veil, nearest), sources)
    }

    /// The sky along `dir`, with its [`source`] bits.
    pub fn sky(&self, dir: Vec3) -> (Vec3, u8) {
        let u = &self.uniform;
        let elevation = dir.y.clamp(-1.0, 1.0).asin();
        let low = 1.0 - (elevation / SKY_TOP_DEGREES.to_radians()).clamp(0.0, 1.0);
        let colour = u
            .sky_zenith
            .truncate()
            .lerp(u.sky_horizon.truncate(), low * low * low);
        let (colour, moon) = self.moon_over(colour, dir);
        let (colour, sun) = self.sun_over(colour, dir);
        let moon = if moon { source::MOON } else { 0 };
        let sun = if sun { source::SUN } else { 0 };
        (colour, source::SKY | moon | sun)
    }

    /// The sky `base` along `dir` with the sun and its corona over it, and
    /// whether either is there.
    fn sun_over(&self, base: Vec3, dir: Vec3) -> (Vec3, bool) {
        let u = &self.uniform;
        let shows = u.fog_colour.w;
        let radius = SUN_RADIUS_DEGREES.to_radians();
        let limb = SUN_LIMB_DEGREES.to_radians();
        let reach = SUN_GLOW_DEGREES.to_radians();
        let away = dir.dot(u.sun_dir.truncate()).clamp(-1.0, 1.0).acos();
        if shows <= 0.0 || away >= reach {
            return (base, false);
        }
        let colour = self.sun_colour();
        let tint = colour / max3(colour).max(1e-4);
        // Out from the disc's edge, in its radii.
        let out = (away - radius).max(0.0) / radius;
        let near = 1.0 / (1.0 + out * SUN_GLOW_FALL);
        let fall = 1.0 - away / reach;
        let lit = base + tint * (near * near * fall * fall * SUN_GLOW_STRENGTH * shows);
        let disc = tint.lerp(Vec3::ONE, SUN_WHITE) * SUN_BRIGHTNESS;
        let edge = ((away - radius + limb) / (2.0 * limb)).clamp(0.0, 1.0);
        let cover = 1.0 - edge * edge * (3.0 - 2.0 * edge);
        (lit.lerp(disc, cover * shows), true)
    }

    /// The air at pixel `(x, y)` of `input`, as `veil_at` in the shader.
    pub fn veil_at(&self, input: &CompositeInput, x: u32, y: u32, surface: f32) -> Vec4 {
        let (w, h) = (input.width, input.height);
        let last = UVec2::new(w, h).map(|side| side.div_ceil(2)).as_ivec2() - 1;
        let at = (Vec2::new(x as f32, y as f32) - 1.0) * 0.5;
        let (low, part) = (at.floor().as_ivec2(), at - at.floor());
        let doublings = |far: f32| far.clamp(0.1, 300_000.0).log2();
        let (mut sum, mut weights, mut alike) = (Vec4::ZERO, 0.0, 0.0f32);
        for i in 0..4 {
            let step = IVec2::new(i & 1, i >> 1);
            let texel = (low + step).clamp(IVec2::ZERO, last).as_uvec2();
            let p = (texel * 2 + 1).min(UVec2::new(w, h) - 1);
            let there = self.pixel_ray(p.x, p.y, w, h, input.depth[(p.y * w + p.x) as usize]);
            let off = (doublings(there.surface) - doublings(surface)) / VEIL_NEAR;
            let near = 1.0 / (1.0 + off.powi(4));
            let side = |part: f32, step: i32| if step == 0 { 1.0 - part } else { part };
            let weight = side(part.x, step.x) * side(part.y, step.y) * near + 1e-5;
            sum += input.veil[(texel.y as i32 * (last.x + 1) + texel.x as i32) as usize] * weight;
            weights += weight;
            alike = alike.max(near);
        }
        let veil = sum / weights;
        if veil.y <= 0.0 {
            return Vec4::ZERO;
        }
        let middle = veil.z / veil.y * 1_000.0;
        let before = (surface / (2.0 * middle)).clamp(0.0, 1.0);
        veil * (before + (1.0 - before) * alike)
    }

    /// `x`, 0 to 1, in a few tones with soft edges.
    pub(super) fn in_tones(x: f32) -> f32 {
        let steps = x.clamp(0.0, 1.0) * (VEIL_TONES - 1.0);
        let half = VEIL_BLEND * 0.5;
        (steps.floor() + smoothstep(0.5 - half, 0.5 + half, steps.fract())) / (VEIL_TONES - 1.0)
    }

    fn haze_before(&self, distance: f32) -> f32 {
        let u = &self.uniform;
        (0..4).fold(0.0, |amount, i| {
            let edge = u.haze_bands[i];
            let t = smoothstep(edge * 0.6, edge * 1.6, distance);
            amount + (u.haze_amounts[i] - amount) * t
        })
    }

    /// `base`, seen along `dir`, with the fog and the clouds of `veil` over
    /// it, and its [`source`] bits.
    pub fn veil_over(&self, base: Vec3, veil: Vec4, dir: Vec3) -> (Vec3, u8) {
        let u = &self.uniform;
        if veil.y <= 0.002 {
            return (base, 0);
        }
        let light = Self::in_tones(veil.x / veil.y);
        let cloudy = (veil.w / veil.y).clamp(0.0, 1.0);
        let sun = self.sun_colour() * u.fog_colour.w;
        let toward_sun = dir.dot(u.sun_dir.truncate()).max(0.0);
        let glow = toward_sun.powf(12.0) * (1.0 - veil.y * 0.8) * VEIL_SUN_GLOW;
        let [dark, body, lit] = u.cloud_tones.map(|tone| tone.truncate());
        let dark = dark.lerp(body, (light * 2.0).clamp(0.0, 1.0));
        let cloud = dark.lerp(lit, (light * 2.0 - 1.0).clamp(0.0, 1.0));
        let air = u.fog_colour.truncate();
        let fog = air.lerp(self.sun_colour(), FOG_SUN_TINT * u.fog_colour.w) * (0.6 + 0.6 * light);
        let colour = fog.lerp(cloud, cloudy) + sun * glow;
        let hazy = self.haze_before(veil.z / veil.y * 1_000.0)
            * cloudy
            * (1.0 - HAZE_IS_LOW * smoothstep(0.0, 0.5, dir.y));
        let colour = colour.lerp(air.lerp(u.sky_horizon.truncate(), 0.75), hazy);
        let sources = if cloudy < 1.0 { source::HAZE } else { 0 }
            | if cloudy > 0.0 { source::CLOUD } else { 0 };
        (base.lerp(colour, veil.y.clamp(0.0, 1.0)), sources)
    }

    /// How far off a surface `away` along `dir` is as the haze goes.
    pub fn haze_distance(&self, away: f32, dir: Vec3) -> f32 {
        let u = &self.uniform;
        if u.haze_amounts.w >= 1.0 && away >= u.haze_bands.w {
            return away;
        }
        let level = away * dir.xz().length();
        let over = dir.y * away + level * level / (2.0 * HAZE_PLANET);
        let high = 1.0 + (HAZE_HIGH - 1.0) * smoothstep(0.0, HAZE_HIGH_UP, over);
        away * (high + (HAZE_HIGHEST - high) * smoothstep(HAZE_HIGH_UP, HAZE_HIGHEST_UP, over))
    }

    /// Haze over `surface` `away` metres along `dir`, with its [`source`]
    /// bits (0 when there is none).
    pub fn haze(&self, surface: Vec3, away: f32, dir: Vec3) -> (Vec3, u8) {
        let u = &self.uniform;
        let distance = self.haze_distance(away, dir);
        let band = u
            .haze_bands
            .to_array()
            .iter()
            .filter(|&&edge| distance >= edge)
            .count();
        if band == 0 {
            return (surface, 0);
        }
        let amount = u.haze_amounts[band - 1];
        let toward_sun =
            dir.dot(u.sun_dir.truncate()).max(0.0).powf(4.0) * HAZE_SUN_TINT * u.fog_colour.w;
        let air = u
            .fog_colour
            .truncate()
            .lerp(u.sky_horizon.truncate(), band as f32 / 4.0);
        let tint = air.lerp(self.sun_colour(), toward_sun);
        let sources = source::HAZE | if toward_sun > 0.0 { source::SUN } else { 0 };
        (surface.lerp(tint, amount), sources)
    }

    /// Both passes over a whole frame. The shader leaves HDR for the bloom
    /// and the tone curve; here it is brought into range by its largest
    /// channel, which keeps its hue.
    pub fn composite(&self, input: &CompositeInput) -> Vec<CompositePixel> {
        let (w, h) = (input.width, input.height);
        let index = |x: i32, y: i32| {
            (y.clamp(0, h as i32 - 1) as u32 * w + x.clamp(0, w as i32 - 1) as u32) as usize
        };
        let rays: Vec<PixelRay> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| self.pixel_ray(x, y, w, h, input.depth[(y * w + x) as usize]))
            .collect();
        let veils: Vec<Vec4> = (rays.iter().enumerate())
            .map(|(i, ray)| self.veil_at(input, i as u32 % w, i as u32 / w, ray.surface))
            .collect();
        let effects: Vec<(Vec4, u8)> = (rays.iter().zip(&veils))
            .map(|(ray, veil)| self.effects_pixel(ray, *veil))
            .collect();
        let mut out = Vec::with_capacity(rays.len());
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let i = index(x, y);
                let ray = &rays[i];
                let (fx, fx_sources) = effects[i];
                let mut sources = fx_sources;
                let surface_rgb = input.surface[i];
                let (base, base_sources) = if input.id[i] == 0 {
                    let (sky, sources) = self.sky(ray.dir);
                    let (sky, star) = self.stars_over(sky, input.stars[i], ray.dir);
                    let sky = self.moon_rim_over(sky, [x, y], [w, h], ray.dir);
                    let star = if star { source::STAR } else { 0 };
                    (sky, sources | star)
                } else {
                    let surface = Vec3::from_array(surface_rgb.map(srgb_to_linear));
                    self.haze(surface, ray.surface, ray.dir)
                };
                let (base, veil_sources) = self.veil_over(base, veils[i], ray.dir);
                sources |= base_sources | veil_sources;
                let colour = fit_range(base * (1.0 - fx.w) + fx.truncate());
                let covered = sources != 0;
                let rgb = if covered {
                    colour.to_array().map(linear_to_srgb)
                } else {
                    surface_rgb
                };
                out.push(CompositePixel {
                    rgb,
                    covered,
                    sources,
                });
            }
        }
        out
    }
}
