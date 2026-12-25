//! The stars' own pass (night sky plan, step U2): every star of the night is
//! drawn once, as whole pixels, into the STARS target, and the composite lays
//! that over the sky with one read a pixel ([`super::effects`]).
//!
//! - **Which stars.** The field ([`background_stars`]), the same all through a
//!   game, and over it the night's constellations ([`SkyLight::stars`]).
//! - **How they look.** As bright red lights: a near-white body in a red
//!   halo (Casimir, 25 Dec), in the lighting file's colours. A main star's
//!   body is a plus of five pixels, and every other star's is one. A few of
//!   the secondary stars twinkle, on the flames' clock.
//! - **How they move.** They are kept as they are on the celestial sphere and
//!   turned as one ([`SkyLight::sky_turn`]), so they go to the graphics card
//!   again only when the night's constellations change.
//!
//! [`StarsUniform::draw`] is the pass on the CPU, line for line with
//! `star_pass.wesl`, so it can be tested headless.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::mesh::VertexBufferLayout;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::binding_types::uniform_buffer;
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, BufferUsages, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, FragmentState, LoadOp, Operations, PipelineCache, RawBufferVec,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, ShaderStages,
    ShaderType, StoreOp, UniformBuffer, VertexFormat, VertexState, VertexStepMode,
};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::view::ExtractedView;
use bevy::render::{RenderApp, RenderStartup};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use varif_core::{parse_constellations, Constellations, StarLook};

use super::effects::EffectsStep;
use super::id_pass::PixelVistaSurfacePass;
use super::lighting::{linear, LightingKeys, LightingState};
use super::local_lights::light_tick;
use super::params::PassInputs;
use super::sky_light::{background_stars, Brightness, SkyLight, Star};
use super::strategy::StrategyView;
use super::surface::hash_u32;
use super::targets::STARS_FORMAT;
use crate::game::GameWorld;

/// Embedded path for the stars' shader.
pub const STAR_SHADER_PATH: &str = "varif_bevy/view3d/star_pass.wesl";

/// The stars' shader source.
pub const STAR_SHADER_SOURCE: &str = include_str!("star_pass.wesl");

/// The constellations file, built into the program.
pub const CONSTELLATIONS_RON: &str = include_str!("../../../../../data/render/constellations.ron");

/// The most stars drawn at once, the constellations' before the field's.
pub const MAX_STARS: usize = 4_096;

/// Flicker steps a twinkling star takes to its twinkle colour and back: a
/// second. PLACEHOLDER.
pub const TWINKLE_STEPS: u32 = 12;

/// Of a hundred stars of the field, how many have the commonest colour, and
/// how many that or the next. PLACEHOLDER.
pub const FIELD_SHARES: [u32; 2] = [55, 95];

/// Where two stars overlap, the brighter shows.
const BRIGHTER: BlendComponent = BlendComponent {
    src_factor: BlendFactor::One,
    dst_factor: BlendFactor::One,
    operation: BlendOperation::Max,
};

/// A star's tone: its colours' place in [`StarsUniform::bodies`].
const SECONDARY: u32 = 3;
const PRIMARY: u32 = 4;

/// The constellations file, read.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct StarFigures(pub Constellations);

impl Default for StarFigures {
    fn default() -> Self {
        let read = parse_constellations(CONSTELLATIONS_RON);
        StarFigures(read.expect("the built-in constellations file reads"))
    }
}

/// A star as it goes to the graphics card: its direction's three floats, as
/// bits, then its tone in the low eight bits and its beat above them.
pub type StarPoint = [u32; 4];

/// The step of the second a star's twinkle begins on, from 1, or 0 if it
/// never does. Only the secondary stars twinkle, `share` of them.
pub fn beat(star: &Star, share: f32) -> u32 {
    let hash = hash_u32(star.seed.wrapping_mul(0x9e37_79b1) ^ 0x5bd1_e995);
    if star.brightness != Brightness::Secondary || (hash % 1_000) as f32 >= share * 1_000.0 {
        return 0;
    }
    1 + hash / 1_000 % TWINKLE_STEPS
}

/// How far a star of `beat` is turned to its twinkle colour at flicker step
/// `step`, 0 to 1.
pub fn twinkle(beat: u32, step: u32) -> f32 {
    if beat == 0 {
        return 0.0;
    }
    let half = (TWINKLE_STEPS / 2) as f32;
    let at = (step.wrapping_add(beat - 1) % TWINKLE_STEPS) as f32;
    1.0 - (at - half).abs() / half
}

fn tone(star: &Star) -> u32 {
    match star.brightness {
        Brightness::Primary => PRIMARY,
        Brightness::Secondary => SECONDARY,
        Brightness::Field => {
            let part = hash_u32(star.seed ^ 0x2f0b_4c47) % 100;
            FIELD_SHARES.iter().filter(|&&share| part >= share).count() as u32
        }
    }
}

/// The stars to draw: as much of `field` as there is room for beside
/// `figures`.
pub fn star_points(field: &[Star], figures: &[Star], twinkle_share: f32) -> Vec<StarPoint> {
    let figures = &figures[..figures.len().min(MAX_STARS)];
    let field = &field[..field.len().min(MAX_STARS - figures.len())];
    field
        .iter()
        .chain(figures)
        .map(|star| {
            let [x, y, z] = star.dir.to_array().map(f32::to_bits);
            [x, y, z, tone(star) | beat(star, twinkle_share) << 8]
        })
        .collect()
}

/// The stars drawn this frame.
#[derive(Resource, ExtractResource, Clone, Debug)]
#[extract_app(bevy::render::RenderApp)]
pub struct StarsFrame {
    /// Shared with the render world, and a new list only when they change.
    pub points: Arc<Vec<StarPoint>>,
    /// The turn of the celestial sphere, into the view's frame.
    pub turn: Mat3,
    /// How much of the stars shows, 0 to 1. At 0 the pass is not run.
    pub show: f32,
    pub time_step: u32,
    pub look: StarLook,
}

/// What [`update_stars`] made its list of stars from.
#[derive(Default)]
pub(crate) struct MadeFrom {
    seed: Option<u64>,
    field: Vec<Star>,
    figures: Vec<Star>,
}

/// Works out this frame's [`StarsFrame`].
pub(crate) fn update_stars(
    mut commands: Commands,
    world: Option<Res<GameWorld>>,
    sky: Option<Res<SkyLight>>,
    (light, keys): (Res<LightingState>, Res<LightingKeys>),
    figures: Res<StarFigures>,
    strategy: Option<Res<StrategyView>>,
    time: Res<Time>,
    frame: Option<ResMut<StarsFrame>>,
    mut made_from: Local<MadeFrom>,
) {
    let (Some(world), Some(sky)) = (world, sky) else {
        return;
    };
    let look = keys.0.stars;
    let seed = world.0.game_seed();
    let is_new_game = made_from.seed != Some(seed);
    if is_new_game {
        made_from.seed = Some(seed);
        made_from.field = background_stars(seed, figures.0.background_stars);
    }
    // By day and under cloud none show, and last night's do no harm.
    let has_turned = !sky.stars.is_empty() && sky.stars != made_from.figures;
    if has_turned {
        made_from.figures.clone_from(&sky.stars);
    }
    let points = match &frame {
        Some(frame) if !is_new_game && !has_turned && frame.look == look => frame.points.clone(),
        _ => Arc::new(star_points(
            &made_from.field,
            &made_from.figures,
            look.twinkle_share,
        )),
    };
    let on_the_map = strategy.is_some_and(|s| s.active);
    let wanted = StarsFrame {
        points,
        turn: sky.sky_turn,
        show: if on_the_map { 0.0 } else { light.star_show },
        time_step: light_tick(time.elapsed_secs_f64()) as u32,
        look,
    };
    match frame {
        Some(mut frame) => *frame = wanted,
        None => commands.insert_resource(wanted),
    }
}

/// The uniform `star_pass.wesl` reads.
#[derive(Clone, Copy, Debug, ShaderType)]
pub struct StarsUniform {
    pub clip_from_sky: Mat4,
    /// The field's three colours, the secondary stars' and the primary
    /// stars', linear.
    pub bodies: [Vec4; 5],
    pub halos: [Vec4; 5],
    /// The outer edge of a constellation star's halo.
    pub fringe: Vec4,
    pub twinkle: Vec4,
    /// The target's size, in pixels.
    pub size: Vec2,
    pub time_step: u32,
}

impl StarsUniform {
    /// `frame` for a camera at `world_from_view`, on a target of `size`.
    pub fn new(
        frame: &StarsFrame,
        clip_from_view: Mat4,
        world_from_view: Mat4,
        size: UVec2,
    ) -> StarsUniform {
        let look = &frame.look;
        let [common, some, rare] = look.field;
        let tones = [common, some, rare, look.secondary, look.primary];
        let view_from_world = Mat3::from_mat4(world_from_view).transpose();
        StarsUniform {
            clip_from_sky: clip_from_view * Mat4::from_mat3(view_from_world * frame.turn),
            bodies: tones.map(|tone| linear(tone.body).extend(1.0)),
            halos: tones.map(|tone| linear(tone.halo).extend(1.0)),
            fringe: linear(look.fringe).extend(1.0),
            twinkle: linear(look.twinkle_colour).extend(1.0),
            size: size.as_vec2(),
            time_step: frame.time_step,
        }
    }

    /// The STARS target with `points` drawn into it: a linear colour, and 1
    /// where there is a star.
    pub fn draw(&self, points: &[StarPoint]) -> Vec<Vec4> {
        let size = self.size.as_ivec2();
        let mut target = vec![Vec4::ZERO; (size.x * size.y) as usize];
        for &[x, y, z, kind] in points {
            let dir = Vec3::from_array([x, y, z].map(f32::from_bits));
            let clip = self.clip_from_sky * dir.extend(0.0);
            if clip.w <= 1e-4 {
                continue;
            }
            let ndc = Vec2::new(clip.x, clip.y) / clip.w;
            let at = (Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * self.size).floor();
            let tone = (kind & 0xff).min(PRIMARY);
            let turned = twinkle(kind >> 8, self.time_step);
            let body = self.bodies[tone as usize].lerp(self.twinkle, turned);
            let main = i32::from(tone == PRIMARY);
            let reach = 1 + main;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let colour = match dx.abs() + dy.abs() - main {
                        ..=0 => body,
                        1 => self.halos[tone as usize],
                        2 if tone >= SECONDARY => self.fringe,
                        _ => continue,
                    };
                    let pixel = at.as_ivec2() + IVec2::new(dx, dy);
                    let on_target = pixel.cmpge(IVec2::ZERO).all() && pixel.cmplt(size).all();
                    if on_target {
                        let there = &mut target[(pixel.y * size.x + pixel.x) as usize];
                        *there = there.max(colour);
                    }
                }
            }
        }
        target
    }
}

/// Registers the shader, the resources and the pass (no pass in headless
/// tests without `RenderApp`).
pub(crate) fn build_star_pass(app: &mut App) {
    app.world_mut()
        .resource_mut::<EmbeddedAssetRegistry>()
        .insert_asset(
            PathBuf::new(),
            Path::new(STAR_SHADER_PATH),
            STAR_SHADER_SOURCE.as_bytes(),
        );
    app.init_resource::<StarFigures>()
        .add_plugins(ExtractResourcePlugin::<StarsFrame>::default());
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<StarBuffer>()
        .add_systems(RenderStartup, init_star_pipeline)
        .add_systems(
            Core3d,
            star_pass
                .in_set(Core3dSystems::PostProcess)
                .after(EffectsStep::Volumes)
                .before(EffectsStep::Composite),
        );
}

#[derive(Resource)]
struct StarPipeline {
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedRenderPipelineId,
}

/// The stars on the graphics card, and the list they were copied from.
#[derive(Resource)]
struct StarBuffer {
    from: Option<Arc<Vec<StarPoint>>>,
    buffer: RawBufferVec<StarPoint>,
}

impl Default for StarBuffer {
    fn default() -> Self {
        StarBuffer {
            from: None,
            buffer: RawBufferVec::new(BufferUsages::VERTEX),
        }
    }
}

fn init_star_pipeline(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    pipeline_cache: Res<PipelineCache>,
) {
    let shader: Handle<Shader> = asset_server.load(format!("embedded://{STAR_SHADER_PATH}"));
    let layout = BindGroupLayoutDescriptor::new(
        "pixel_vista_star_layout",
        &BindGroupLayoutEntries::single(
            ShaderStages::VERTEX_FRAGMENT,
            uniform_buffer::<StarsUniform>(false),
        ),
    );
    let pipeline = pipeline_cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("pixel_vista_star_pipeline".into()),
        layout: vec![layout.clone()],
        vertex: VertexState {
            shader: shader.clone(),
            entry_point: Some("star_vertex".into()),
            buffers: vec![VertexBufferLayout::from_vertex_formats(
                VertexStepMode::Instance,
                [VertexFormat::Float32x3, VertexFormat::Uint32],
            )],
            ..default()
        },
        fragment: Some(FragmentState {
            shader,
            entry_point: Some("star_fragment".into()),
            targets: vec![Some(ColorTargetState {
                format: STARS_FORMAT,
                blend: Some(BlendState {
                    color: BRIGHTER,
                    alpha: BRIGHTER,
                }),
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    commands.insert_resource(StarPipeline { layout, pipeline });
}

/// Draws the stars into the STARS target, while any show.
fn star_pass(
    view: ViewQuery<&ExtractedView, With<PixelVistaSurfacePass>>,
    pass: PassInputs,
    frame: Option<Res<StarsFrame>>,
    pipeline: Option<Res<StarPipeline>>,
    mut stars: ResMut<StarBuffer>,
    mut ctx: RenderContext,
) {
    let view = view.into_inner();
    let (Some(targets), Some(frame), Some(ours)) = (pass.targets, frame, pipeline) else {
        return;
    };
    if frame.show <= 0.0 {
        return;
    }
    let (Some(pipeline), Some(target)) = (
        pass.pipeline_cache.get_render_pipeline(ours.pipeline),
        pass.gpu_images.get(&targets.stars),
    ) else {
        return;
    };
    let is_on_card = |from: &Arc<_>| Arc::ptr_eq(from, &frame.points);
    if !stars.from.as_ref().is_some_and(is_on_card) {
        stars.buffer.values_mut().clone_from(&frame.points);
        stars
            .buffer
            .write_buffer(ctx.render_device(), &pass.render_queue);
        stars.from = Some(frame.points.clone());
    }
    let size = target.texture.size();
    let mut uniform = UniformBuffer::from(StarsUniform::new(
        &frame,
        view.clip_from_view,
        view.world_from_view.to_matrix(),
        UVec2::new(size.width, size.height),
    ));
    uniform.write_buffer(ctx.render_device(), &pass.render_queue);
    let (Some(uniform), Some(points)) = (uniform.binding(), stars.buffer.buffer()) else {
        return;
    };
    let bind_group = ctx.render_device().create_bind_group(
        "pixel_vista_star_bind_group",
        &pass.pipeline_cache.get_bind_group_layout(&ours.layout),
        &BindGroupEntries::single(uniform),
    );
    let mut draw = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("pixel_vista_star_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &target.texture_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Default::default()),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    draw.set_pipeline(pipeline);
    draw.set_bind_group(0, &bind_group, &[]);
    draw.set_vertex_buffer(0, *points.slice(..));
    draw.draw(0..6, 0..frame.points.len() as u32);
}

#[cfg(test)]
mod tests {
    use super::super::sky_light::celestial;
    use super::super::tests::{validate_wgsl, view3d_app};
    use super::*;
    use bevy::camera::{CameraProjection, PerspectiveProjection};
    use varif_core::SkyState;

    const SIZE: UVec2 = UVec2::new(640, 360);

    fn star(dir: Vec3, brightness: Brightness, seed: u32) -> Star {
        Star {
            dir,
            brightness,
            seed,
        }
    }

    /// `stars` seen at 60 degrees across, `yaw` degrees right of toward
    /// `NEG_Z` and `up` degrees up, at flicker step `step`.
    fn seen(stars: &[Star], yaw: f32, up: f32, step: u32) -> Vec<Vec4> {
        let aspect = SIZE.x as f32 / SIZE.y as f32;
        let projection = PerspectiveProjection {
            fov: 2.0 * (30f32.to_radians().tan() / aspect).atan(),
            aspect_ratio: aspect,
            ..default()
        };
        let looking = Quat::from_euler(EulerRot::YXZ, -yaw.to_radians(), up.to_radians(), 0.0);
        let look = LightingKeys::default().0.stars;
        let frame = StarsFrame {
            points: Arc::new(star_points(stars, &[], look.twinkle_share)),
            turn: Mat3::IDENTITY,
            show: 1.0,
            time_step: step,
            look,
        };
        let camera = Mat4::from_rotation_translation(looking, Vec3::new(40.0, 3.0, -9.0));
        StarsUniform::new(&frame, projection.get_clip_from_view(), camera, SIZE).draw(&frame.points)
    }

    /// The pixels with a star on them, and their colours.
    fn lit(target: &[Vec4]) -> Vec<(IVec2, Vec3)> {
        let at = |i: usize| IVec2::new(i as i32 % SIZE.x as i32, i as i32 / SIZE.x as i32);
        let drawn = target.iter().enumerate().filter(|(_, c)| c.w > 0.0);
        drawn.map(|(i, c)| (at(i), c.truncate())).collect()
    }

    /// Through the middle of a pixel near the middle of the view.
    fn ahead() -> Vec3 {
        let across = 30f32.to_radians().tan() * 2.0 / SIZE.x as f32;
        Vec3::new(0.5 * across, 0.5 * across, -1.0).normalize()
    }

    /// The pixels of `drawn` in `rgb`, from `heart`.
    fn in_colour(drawn: &[(IVec2, Vec3)], heart: IVec2, rgb: varif_core::Rgb) -> Vec<IVec2> {
        let of = drawn.iter().filter(|(_, c)| *c == linear(rgb));
        of.map(|(at, _)| (*at - heart).abs()).collect()
    }

    /// A main star's body is a plus of five pixels and every other star's is
    /// one, whatever halo is round it.
    #[test]
    fn a_star_is_a_pale_body_in_a_red_halo() {
        let look = LightingKeys::default().0.stars;
        let heart = IVec2::new(320, 179);
        let drawn = |brightness| lit(&seen(&[star(ahead(), brightness, 1)], 0.0, 0.0, 0));

        let main = drawn(Brightness::Primary);
        let body = in_colour(&main, heart, look.primary.body);
        assert_eq!(body.len(), 5);
        assert!(body.iter().all(|off| off.x + off.y <= 1));
        let halo = in_colour(&main, heart, look.primary.halo);
        assert_eq!(halo.len(), 8);
        assert!(halo.iter().all(|off| off.x + off.y == 2));
        assert_eq!(in_colour(&main, heart, look.fringe).len(), 8);
        assert_eq!(main.len(), 21);

        let other = drawn(Brightness::Secondary);
        assert_eq!(in_colour(&other, heart, look.secondary.body), [IVec2::ZERO]);
        assert_eq!(in_colour(&other, heart, look.secondary.halo).len(), 4);
        assert_eq!(in_colour(&other, heart, look.fringe), [IVec2::ONE; 4]);
        assert_eq!(other.len(), 9);

        let field = drawn(Brightness::Field);
        let is_field = |tone: &&varif_core::StarTone| {
            in_colour(&field, heart, tone.body) == [IVec2::ZERO]
                && in_colour(&field, heart, tone.halo).len() == 4
        };
        assert_eq!(look.field.iter().filter(is_field).count(), 1);
        assert_eq!(field.len(), 5);
    }

    /// One behind the camera is not drawn, and one at the edge of the view
    /// loses only what is past it.
    #[test]
    fn stars_out_of_view_are_not_drawn() {
        let at = |dir| lit(&seen(&[star(dir, Brightness::Primary, 1)], 0.0, 0.0, 0)).len();
        assert_eq!(at(-ahead()), 0);
        assert_eq!(at(Vec3::X), 0);
        let half = 30f32.to_radians().tan();
        // The three columns of its 21 pixels that are left of the edge.
        assert_eq!(at(Vec3::new(half * 0.9999, 0.001, -1.0)), 3 + 5 + 5);
        assert_eq!(at(Vec3::new(half * 1.02, 0.001, -1.0)), 0);
    }

    /// Where two fall on one pixel, the brighter shows, whichever is drawn
    /// first: a halo never dims a body.
    #[test]
    fn a_brighter_star_lies_over_a_fainter() {
        let main = star(ahead(), Brightness::Primary, 1);
        let field = star(ahead(), Brightness::Field, 2);
        let alone = seen(&[main], 0.0, 0.0, 0);
        assert_eq!(seen(&[main, field], 0.0, 0.0, 0), alone);
        assert_eq!(seen(&[field, main], 0.0, 0.0, 0), alone);
    }

    /// About a tenth of the secondary stars twinkle, in twelve steps a second
    /// to the other colour and back, and not all together; no other star
    /// does.
    #[test]
    fn a_tenth_of_the_secondary_stars_twinkle() {
        let beats = |brightness| -> Vec<u32> {
            (0..2_000)
                .map(|seed| beat(&star(Vec3::Y, brightness, seed), 0.1))
                .filter(|&beat| beat != 0)
                .collect()
        };
        assert!(beats(Brightness::Field).is_empty());
        assert!(beats(Brightness::Primary).is_empty());
        let moving = beats(Brightness::Secondary);
        assert!((150..250).contains(&moving.len()), "{}", moving.len());
        assert!(moving.iter().any(|&b| b != moving[0]));
        for beat in moving {
            let second = |from: u32| -> Vec<f32> {
                (from..from + TWINKLE_STEPS)
                    .map(|step| twinkle(beat, step))
                    .collect()
            };
            assert!(second(0).contains(&0.0) && second(0).contains(&1.0));
            assert_eq!(second(0), second(TWINKLE_STEPS), "it repeats every second");
        }
        assert!((0..24).all(|step| twinkle(0, step) == 0.0));
    }

    /// The bundled field puts about as many stars in a view as Iyve's proof
    /// has, whichever way it looks, most of them in the darkest colour.
    #[test]
    fn a_view_holds_a_hundred_and_fifty_stars_or_so() {
        let count = StarFigures::default().0.background_stars;
        let field = background_stars(7, count);
        let look = LightingKeys::default().0.stars;
        let mut by_tone = [0; 3];
        for yaw in [0.0, 60.0, 120.0, 180.0, 240.0, 300.0] {
            for up in [-40.0, 10.0, 60.0] {
                let drawn = lit(&seen(&field, yaw, up, 0));
                let of = |rgb| drawn.iter().filter(|(_, c)| *c == linear(rgb)).count();
                let bodies = look.field.map(|tone| of(tone.body));
                let count = bodies.iter().sum::<usize>();
                assert!((100..=200).contains(&count), "{yaw} {up}: {count}");
                for (sum, here) in by_tone.iter_mut().zip(bodies) {
                    *sum += here;
                }
            }
        }
        assert!(by_tone[0] > by_tone[1] && by_tone[1] > 3 * by_tone[2] && by_tone[2] > 0);
    }

    /// However many the file asks for, the constellations are all drawn.
    #[test]
    fn the_field_gives_way_to_the_constellations() {
        let field = background_stars(7, MAX_STARS as u32 * 2);
        let figures = [star(celestial(20.0, 5.0), Brightness::Primary, 9); 30];
        let points = star_points(&field, &figures, 0.1);
        assert_eq!(points.len(), MAX_STARS);
        assert_eq!(points.iter().filter(|p| p[3] & 0xff == PRIMARY).count(), 30);
        assert!(StarFigures::default().0.background_stars as usize <= MAX_STARS - 500);
    }

    /// The stars are out at night and not on the map, and stay one list, so
    /// they go to the graphics card once and not every frame.
    #[test]
    fn the_stars_are_listed_once_a_night() {
        let mut world = crate::load_built_in_world().unwrap();
        world.weather_override = Some(SkyState::Clear);
        (world.hour, world.minute) = (0, 0);
        let mut app = view3d_app(1280, 720);
        app.insert_resource(GameWorld(world));
        app.update();
        app.update();
        let night = app.world().resource::<StarsFrame>().clone();
        assert_eq!(night.show, 1.0);
        assert!(night.points.len() > 3_000);
        app.world_mut().resource_mut::<GameWorld>().0.minute = 5;
        app.update();
        let later = app.world().resource::<StarsFrame>().clone();
        assert!(Arc::ptr_eq(&night.points, &later.points));
        assert_ne!(night.turn, later.turn, "the sky has turned");
        // The strategy map's own switch would turn it off with no map open.
        let world = app.world_mut();
        world.resource_mut::<StrategyView>().active = true;
        world.run_system_cached(update_stars).expect("it runs");
        assert_eq!(app.world().resource::<StarsFrame>().show, 0.0);
    }

    #[test]
    fn the_star_shader_validates_and_has_the_numbers_here() {
        use bevy::shader::{Shader, ShaderCache, ShaderCacheSource};
        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => Ok(String::new()),
            });
        let id = AssetId::from(bevy::asset::uuid::Uuid::from_u128(42));
        cache.set_shader(id, Shader::from_wesl(STAR_SHADER_SOURCE, STAR_SHADER_PATH));
        let wgsl = cache.get(0, id, &[]).expect("star_pass.wesl compiles");
        validate_wgsl(&wgsl);
        for line in [
            format!("SECONDARY: u32 = {SECONDARY}u;"),
            format!("PRIMARY: u32 = {PRIMARY}u;"),
            format!("TWINKLE_STEPS: u32 = {TWINKLE_STEPS}u;"),
        ] {
            assert!(STAR_SHADER_SOURCE.contains(&line), "{line}");
        }
    }
}
