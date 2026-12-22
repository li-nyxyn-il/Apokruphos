//! The CPU reference that matches effects.wesl, and the hue checks built on it.

use super::*;

/// What an effect pixel was made from, for the hue check.
pub mod source {
    pub const SKY: u8 = 1;
    pub const HAZE: u8 = 2;
    pub const SUN: u8 = 4;
    pub const FIRE: u8 = 8;
    pub const STAR: u8 = 16;
    pub const SMOKE: u8 = 32;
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

/// One frame's surface buffers after the LUT + outline pass, for the CPU
/// composite: sRGB pixels, ids and the depth (Bevy's reverse-Z NDC).
#[derive(Clone, Debug)]
pub struct CompositeInput {
    pub width: u32,
    pub height: u32,
    pub surface: Vec<[u8; 3]>,
    pub id: Vec<u16>,
    pub depth: Vec<f32>,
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

    /// The place on the gold ramp of a star in dome `cell`, if there is one.
    fn star_at(&self, cell: IVec2) -> Option<f32> {
        let u = &self.uniform;
        u.stars[..(u.star_count as usize).min(MAX_STARS)]
            .iter()
            .find(|s| {
                let star = (Vec2::new(s.x.atan2(-s.z), s.y.clamp(-1.0, 1.0).asin()) / u.dome_cell)
                    .floor()
                    .as_ivec2();
                star == cell
            })
            .map(|s| s.w)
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

    /// The ray through pixel `(x, y)` of a `width × height` target.
    pub fn pixel_ray(&self, x: u32, y: u32, width: u32, height: u32, depth: f32) -> PixelRay {
        let uv = (Vec2::new(x as f32, y as f32) + 0.5) / Vec2::new(width as f32, height as f32);
        let ndc = Vec2::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let near = self.uniform.view_from_clip * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        let view_dir = (near.truncate() / near.w).normalize();
        let dir = (self.uniform.world_from_view * view_dir.extend(0.0))
            .truncate()
            .normalize();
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

    fn fog_over(&self, ray: &PixelRay) -> Vec4 {
        let u = &self.uniform;
        if u.fog_max.w < 0.5 {
            return Vec4::ZERO;
        }
        let (lo, hi) = (u.fog_min.truncate(), u.fog_max.truncate());
        let (t0, t1) = Self::box_span(ray, lo, hi);
        if t1 <= t0 {
            return Vec4::ZERO;
        }
        let dt = (t1 - t0) / MARCH_STEPS as f32;
        let mut depth = 0.0;
        for i in 0..MARCH_STEPS {
            let p = ray.origin + ray.dir * (t0 + (i as f32 + 0.5) * dt);
            let up = ((p.y - lo.y) / (hi.y - lo.y).max(1e-3)).clamp(0.0, 1.0);
            depth += u.fog_min.w * (1.0 - up) * dt;
        }
        let alpha = posterise(1.0 - (-depth).exp());
        let colour = self
            .ramp_colour(u.haze_row, FOG_COLOUR_POS)
            .lerp(self.sun_colour(), FOG_SUN_TINT);
        (colour * alpha).extend(alpha)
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
        let colour = self
            .ramp_colour(u.haze_row, SMOKE_COLOUR_POS)
            .lerp(self.sun_colour(), FOG_SUN_TINT);
        (colour * alpha).extend(alpha)
    }

    /// One EFFECTS texel, premultiplied, with its [`source`] bits.
    pub fn effects_pixel(&self, ray: &PixelRay) -> (Vec4, u8) {
        let u = &self.uniform;
        let over = |front: Vec4, back: Vec4| front + back * (1.0 - front.w);
        let mut out = self.fog_over(ray);
        let mut sources = if out.w > 0.0 {
            source::HAZE | source::SUN
        } else {
            0
        };
        let fog_start = Self::box_span(ray, u.fog_min.truncate(), u.fog_max.truncate()).0;
        for (k, spot) in u.fires.iter().enumerate().take(u.fire_count as usize) {
            let fire = self.fire_over(ray, k);
            if fire.w <= 0.0 {
                continue;
            }
            sources |= source::FIRE;
            let to_fire = (spot.truncate() - ray.origin).dot(ray.dir);
            out = if to_fire < fog_start {
                over(fire, out)
            } else {
                over(out, fire)
            };
        }
        for (k, top) in u.smokes.iter().enumerate().take(u.smoke_count as usize) {
            let smoke = self.smoke_over(ray, k);
            if smoke.w <= 0.0 {
                continue;
            }
            sources |= source::SMOKE | source::HAZE | source::SUN;
            let to_smoke = (top.truncate() - ray.origin).dot(ray.dir);
            out = if to_smoke < fog_start {
                over(smoke, out)
            } else {
                over(out, smoke)
            };
        }
        (out, sources)
    }

    /// The sky along `dir`, with its [`source`] bits.
    pub fn sky(&self, dir: Vec3) -> (Vec3, u8) {
        let u = &self.uniform;
        let elevation = dir.y.clamp(-1.0, 1.0).asin();
        let azimuth = dir.x.atan2(-dir.z);
        let steps = self.ramps[u.sky_row as usize].len().max(1);
        let pos = 1.0 - (elevation / SKY_TOP_DEGREES.to_radians()).clamp(0.0, 1.0);
        let levels = SKY_BANDS * (steps - 1) as f32;
        let x = pos * levels;
        let cell = (Vec2::new(azimuth, elevation) / u.dome_cell)
            .floor()
            .as_ivec2();
        let bayer = [0.125, 0.625, 0.875, 0.375];
        let threshold = bayer[(cell.x & 1) as usize + 2 * (cell.y & 1) as usize];
        let level = x.floor() + if x.fract() > threshold { 1.0 } else { 0.0 };
        let mut colour = self.ramp_colour(u.sky_row, level.min(levels) / levels.max(1.0));
        let to_sun = dir.dot(u.sun_dir.truncate()).clamp(-1.0, 1.0).acos();
        if to_sun < SUN_RADIUS_DEGREES.to_radians() {
            return (self.sun_colour(), source::SUN);
        }
        if let Some(pos) = self.star_at(cell) {
            return (self.ramp_colour(u.gold_row, pos), source::STAR);
        }
        let mut sources = source::SKY;
        let glow_reach = SUN_GLOW_DEGREES.to_radians();
        if to_sun < glow_reach {
            let glow = posterise(1.0 - to_sun / glow_reach) * SUN_GLOW_STRENGTH;
            if glow > 0.0 {
                colour = colour.lerp(self.ramp_colour(u.gold_row, 0.75), glow);
                sources |= source::SUN;
            }
        }
        (colour, sources)
    }

    /// Haze over `surface` at `distance` along `dir`, with its [`source`]
    /// bits (0 when there is none).
    pub fn haze(&self, surface: Vec3, distance: f32, dir: Vec3) -> (Vec3, u8) {
        let u = &self.uniform;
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
        let toward_sun = dir.dot(u.sun_dir.truncate()).max(0.0).powf(4.0) * HAZE_SUN_TINT;
        let tint = self
            .ramp_colour(u.haze_row, band as f32 / 4.0)
            .lerp(self.sun_colour(), toward_sun);
        let sources = source::HAZE | if toward_sun > 0.0 { source::SUN } else { 0 };
        (surface.lerp(tint, amount), sources)
    }

    fn bright(c: Vec4) -> Vec3 {
        let top = max3(c.truncate());
        if top <= 1.0 {
            Vec3::ZERO
        } else {
            c.truncate() * ((top - 1.0) / top)
        }
    }

    /// Both passes over a whole frame.
    pub fn composite(&self, input: &CompositeInput) -> Vec<CompositePixel> {
        let (w, h) = (input.width, input.height);
        let index = |x: i32, y: i32| {
            (y.clamp(0, h as i32 - 1) as u32 * w + x.clamp(0, w as i32 - 1) as u32) as usize
        };
        let rays: Vec<PixelRay> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| self.pixel_ray(x, y, w, h, input.depth[(y * w + x) as usize]))
            .collect();
        let effects: Vec<(Vec4, u8)> = rays.iter().map(|ray| self.effects_pixel(ray)).collect();
        let taps: [(i32, i32, f32); 12] = [
            (1, 0, 0.16),
            (-1, 0, 0.16),
            (0, 1, 0.16),
            (0, -1, 0.16),
            (2, 2, 0.08),
            (-2, 2, 0.08),
            (2, -2, 0.08),
            (-2, -2, 0.08),
            (4, 0, 0.04),
            (-4, 0, 0.04),
            (0, 4, 0.04),
            (0, -4, 0.04),
        ];
        let mut out = Vec::with_capacity(rays.len());
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let i = index(x, y);
                let ray = &rays[i];
                let (fx, fx_sources) = effects[i];
                let mut sources = fx_sources;
                let surface_rgb = input.surface[i];
                let (base, base_sources) = if input.id[i] == 0 {
                    self.sky(ray.dir)
                } else {
                    let surface = Vec3::from_array(surface_rgb.map(srgb_to_linear));
                    self.haze(surface, ray.surface, ray.dir)
                };
                sources |= base_sources;
                let mut colour = base * (1.0 - fx.w) + fit_range(fx.truncate());
                let mut bloom = Self::bright(fx) * 0.2;
                for (dx, dy, weight) in taps {
                    let (tap, tap_sources) = effects[index(x + dx, y + dy)];
                    let b = Self::bright(tap);
                    if b != Vec3::ZERO {
                        sources |= tap_sources & source::FIRE;
                    }
                    bloom += b * weight;
                }
                colour = fit_range(colour + bloom * self.uniform.bloom_strength);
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

/// OKLab hue (radians) and chroma of an sRGB colour.
pub fn hue_chroma(rgb: [u8; 3]) -> (f64, f64) {
    let [_, a, b] = oklab(rgb);
    (b.atan2(a), a.hypot(b))
}

/// Below this OKLab chroma a colour is grey and has no hue to check.
pub const GREY_CHROMA: f64 = 0.03;

/// How far outside its endpoints' hues a blend may stray, in degrees (the
/// blend is linear in RGB, its hue is read in OKLab). PLACEHOLDER.
pub const HUE_TOLERANCE_DEGREES: f64 = 10.0;

/// The smallest arc of hues holding every hue in `hues`, as a start and a
/// width in radians, or `None` when there are none.
pub fn hue_arc(hues: &[f64]) -> Option<(f64, f64)> {
    use std::f64::consts::TAU;
    let mut sorted: Vec<f64> = hues.iter().map(|h| h.rem_euclid(TAU)).collect();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    // The arc is everything but the widest gap between neighbouring hues.
    let (mut gap, mut after) = (sorted[0] + TAU - sorted[n - 1], 0);
    for i in 1..n {
        let g = sorted[i] - sorted[i - 1];
        if g > gap {
            gap = g;
            after = i;
        }
    }
    Some((sorted[after], TAU - gap))
}

/// The effect hue check (D19): every covered pixel's hue lies within the
/// arc of the hues it was blended from, its surface colour and the ramps
/// of the effects that touched it, give or take [`HUE_TOLERANCE_DEGREES`].
/// Greys pass. Returns the pixels that fail, by index.
pub fn hue_check(
    palette: &Palette,
    rows: EffectRows,
    input: &CompositeInput,
    output: &[CompositePixel],
) -> Vec<usize> {
    use std::f64::consts::TAU;
    let ramp_rgbs = |row: u32| -> Vec<[u8; 3]> {
        palette.ramps.ramps[row as usize]
            .steps
            .iter()
            .map(|&i| palette.swatches[usize::from(i)].rgb)
            .collect()
    };
    let tolerance = HUE_TOLERANCE_DEGREES.to_radians();
    let mut failing = Vec::new();
    for (i, pixel) in output.iter().enumerate() {
        if !pixel.covered {
            continue;
        }
        let (hue, chroma) = hue_chroma(pixel.rgb);
        if chroma < GREY_CHROMA {
            continue;
        }
        let mut endpoints: Vec<[u8; 3]> = Vec::new();
        if input.id[i] != 0 {
            endpoints.push(input.surface[i]);
        }
        for (bit, row) in [
            (source::SKY, rows.sky),
            (source::HAZE, rows.haze),
            (source::SUN, rows.gold),
            (source::SUN, rows.sun),
            (source::STAR, rows.gold),
            (source::FIRE, rows.torch),
        ] {
            if pixel.sources & bit != 0 {
                endpoints.extend(ramp_rgbs(row));
            }
        }
        let hues: Vec<f64> = endpoints
            .iter()
            .map(|&rgb| hue_chroma(rgb))
            .filter(|&(_, c)| c >= GREY_CHROMA)
            .map(|(h, _)| h)
            .collect();
        let inside = hue_arc(&hues).is_some_and(|(start, width)| {
            let from_start = (hue - start + tolerance).rem_euclid(TAU);
            from_start <= width + 2.0 * tolerance
        });
        // Endpoints that are all grey: a blend of greys is grey, so only a
        // pixel within reach of grey passes.
        if !inside && !(hues.is_empty() && chroma < GREY_CHROMA * 2.0) {
            failing.push(i);
        }
    }
    failing
}
