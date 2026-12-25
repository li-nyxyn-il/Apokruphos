//! What is written over the sky while the party looks at it with a Star
//! Chart (Night Sky Spec, plan step U5): a thin bronze frame, the names of
//! the constellations, and a panel about the Akstada the player picked.
//!
//! - **Names.** Each of the night's Akstada has its name under it. A minor
//!   constellation is named while it is looked at.
//! - **The panel** says how many nights running it has been up and what its
//!   stars are drawn as. It says nothing of what an Akstada means: nobody in
//!   the notes agrees on that.
//!
//! The lines between the stars are part of the picture and not of this
//! ([`crate::render::view3d::star_pass`]). What is looked at and picked is
//! [`StarChart`]'s.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::{Akstada, Sky, MAJORS_PER_NIGHT};

use super::camera::{CanvasFit, CanvasSize};
use super::hud::{BlocksTaps, INK, PANEL};
use super::palette::Palette;
use super::view3d::constellations::{NightLayout, Placed, StarFigures, StarSign};
use super::view3d::star_chart::{in_window, SkyLens, StarChart};
use super::view3d::stargaze::Stargaze;
use crate::game::GameWorld;

/// How far the frame stands in from the edge of the view, and how long its
/// corner ticks are, in canvas pixels. PLACEHOLDER.
const FRAME_INSET: f32 = 3.0;
const TICK: f32 = 8.0;
/// The room a name has across, in logical pixels, and how far it stands
/// below the lowest star, in canvas pixels. PLACEHOLDER.
const NAME_WIDTH: f32 = 240.0;
const NAME_GAP: f32 = 5.0;
/// How high a line of the names is, in canvas pixels, near enough.
const NAME_HEIGHT: f32 = 10.0;

/// The box over the whole canvas that holds the frame.
#[derive(Component)]
pub struct ChartFrame;

/// A part of the frame, with the corner it is at and whether it is upright.
/// The four sides are the box's own border.
#[derive(Component)]
pub(crate) struct Tick {
    right: bool,
    bottom: bool,
    upright: bool,
}

/// The name of a constellation. The first are for the Akstada, in the
/// night's order, and the last for the minor one looked at.
#[derive(Component)]
pub struct StarName(usize);

/// The panel about the picked Akstada, and its two texts.
#[derive(Component)]
pub struct AkstadaPanel;

#[derive(Component)]
pub(crate) enum PanelText {
    Title,
    Body,
}

/// The chart's two colours: the frame, and its ticks and the names.
#[derive(Resource, Clone, Copy)]
pub(crate) struct ChartInk {
    frame: Color,
    gold: Color,
}

impl Default for ChartInk {
    fn default() -> Self {
        let palette = Palette::bundled();
        let colour = |name| {
            let [r, g, b] = palette.swatches[usize::from(palette.swatch(name))].rgb;
            Color::srgb_u8(r, g, b)
        };
        ChartInk {
            frame: colour("Bronze Dark"),
            gold: colour("Ornament Gold"),
        }
    }
}

/// Adds the chart's frame, names and panel to the 3D view.
pub(crate) fn build_stargaze_page(app: &mut App) {
    app.init_resource::<ChartInk>()
        .add_systems(Startup, spawn_chart);
}

fn spawn_chart(mut commands: Commands, ink: Res<ChartInk>) {
    let hidden = Node {
        position_type: PositionType::Absolute,
        display: Display::None,
        ..default()
    };
    commands
        .spawn((
            hidden.clone(),
            BorderColor::all(ink.frame),
            ChartFrame,
            // Behind the HUD's own words and buttons.
            GlobalZIndex(-1),
            Name::new("Star chart frame"),
        ))
        .with_children(|frame| {
            for i in 0..8 {
                let (right, bottom, upright) = (i & 1 != 0, i & 2 != 0, i & 4 != 0);
                frame.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                    BackgroundColor(ink.gold),
                    Tick {
                        right,
                        bottom,
                        upright,
                    },
                ));
            }
        });
    for i in 0..=MAJORS_PER_NIGHT {
        commands.spawn((
            Text::new(""),
            TextFont::from_font_size(16.0),
            TextColor(ink.gold),
            TextLayout::justify(Justify::Center),
            Node {
                width: Val::Px(NAME_WIDTH),
                ..hidden.clone()
            },
            StarName(i),
            GlobalZIndex(-1),
            Name::new("Constellation name"),
        ));
    }
    commands.spawn((
        Node {
            right: Val::Px(16.0),
            top: Val::Percent(25.0),
            width: Val::Px(280.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(8.0),
            padding: UiRect::all(Val::Px(14.0)),
            ..hidden
        },
        // Names and lines behind it would make it hard to read.
        BackgroundColor(PANEL.with_alpha(0.95)),
        BlocksTaps,
        AkstadaPanel,
        Name::new("Akstada panel"),
        children![
            (
                Text::new(""),
                TextFont::from_font_size(20.0),
                TextColor(ink.gold),
                PanelText::Title,
            ),
            (
                Text::new(""),
                TextFont::from_font_size(16.0),
                TextColor(INK),
                PanelText::Body,
            ),
        ],
    ));
}

/// What the panel says of `akstada`, whose stars are drawn as `note`.
pub fn panel_words(sky: &Sky, akstada: Akstada, note: &str) -> String {
    let nights = match sky.streak(akstada) {
        0 | 1 => "It was not up last night.".to_string(),
        nights => format!("It has been up {nights} nights running."),
    };
    // The notes are the artist's own. What follows a semicolon or stands in
    // brackets is not about the shape.
    let shape = note.split([';', '(']).next().unwrap_or(note).trim();
    let shape = shape.replace(" / ", ", ").replace('/', " or ");
    format!("{nights}\n\nOn the chart: {}.", lower_first(&shape))
}

fn lower_first(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or(String::new(), |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

/// Where the middle of `placed`'s name goes on a canvas of `size`, at its
/// top: under its lowest star, or over its highest when there is no room.
/// `None` when the middle of the constellation is out of view.
fn name_at(placed: &Placed, lens: &SkyLens, size: Vec2) -> Option<Vec2> {
    let inside = |at: Vec2| at.cmpge(Vec2::ZERO).all() && at.cmplt(size).all();
    let centre = lens.canvas_at(placed.centre).filter(|at| inside(*at))?;
    let rows = placed
        .stars
        .iter()
        .filter_map(|star| lens.canvas_at(star.dir));
    let (high, low) = rows.fold((centre.y, centre.y), |(high, low), at| {
        (high.min(at.y), low.max(at.y))
    });
    let edge = FRAME_INSET + NAME_GAP;
    let under = low + NAME_GAP;
    let top = if under + NAME_HEIGHT + edge < size.y {
        under
    } else {
        (high - NAME_GAP - NAME_HEIGHT).max(edge)
    };
    Some(Vec2::new(centre.x, top).round())
}

fn show(node: &mut Mut<Node>, shown: bool) {
    let display = if shown { Display::Flex } else { Display::None };
    if node.display != display {
        node.display = display;
    }
}

fn write(text: &mut Mut<Text>, words: &str) {
    if text.0 != words {
        words.clone_into(&mut text.0);
    }
}

/// How the canvas lies in the window.
#[derive(SystemParam)]
pub(crate) struct OnScreen<'w, 's> {
    fit: Res<'w, CanvasFit>,
    size: Res<'w, CanvasSize>,
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
}

impl OnScreen<'_, '_> {
    fn factor(&self) -> f32 {
        self.windows.single().map_or(1.0, Window::scale_factor)
    }

    /// Where a canvas pixel is, in logical pixels of the window.
    fn at(&self, canvas: Vec2) -> Vec2 {
        in_window(&self.fit, canvas, self.factor())
    }

    /// A canvas pixel, in logical ones.
    fn pixel(&self) -> f32 {
        self.fit.scale as f32 / self.factor()
    }
}

/// The frame, and not its ticks.
type IsFrame = (With<ChartFrame>, Without<Tick>);

/// Lays the frame round the view while the chart shows.
pub(crate) fn frame_the_sky(
    (gaze, ink): (Res<Stargaze>, Res<ChartInk>),
    screen: OnScreen,
    mut frames: Query<(&mut Node, &mut BorderColor), IsFrame>,
    mut ticks: Query<(&Tick, &mut Node, &mut BackgroundColor)>,
) {
    let shown = gaze.chart();
    let pixel = screen.pixel();
    for (mut node, mut border) in &mut frames {
        show(&mut node, shown > 0.0);
        let corner = screen.at(Vec2::splat(FRAME_INSET));
        let across = (screen.size.0.as_vec2() - 2.0 * FRAME_INSET) * pixel;
        let wanted = Node {
            left: Val::Px(corner.x),
            top: Val::Px(corner.y),
            width: Val::Px(across.x),
            height: Val::Px(across.y),
            border: UiRect::all(Val::Px(pixel)),
            ..node.clone()
        };
        node.set_if_neq(wanted);
        border.set_if_neq(BorderColor::all(ink.frame.with_alpha(shown)));
    }
    // Laid over the border, which the box's inside begins within.
    let edge = Val::Px(-pixel);
    let (long, thin) = (Val::Px(TICK * pixel), Val::Px(pixel));
    for (tick, mut node, mut colour) in &mut ticks {
        let side = |here: bool| if here { edge } else { Val::Auto };
        let (width, height) = if tick.upright {
            (thin, long)
        } else {
            (long, thin)
        };
        let wanted = Node {
            left: side(!tick.right),
            right: side(tick.right),
            top: side(!tick.bottom),
            bottom: side(tick.bottom),
            width,
            height,
            ..node.clone()
        };
        node.set_if_neq(wanted);
        colour.set_if_neq(BackgroundColor(ink.gold.with_alpha(shown)));
    }
}

/// Puts the names by their constellations.
pub(crate) fn name_the_figures(
    (gaze, chart, ink): (Res<Stargaze>, Res<StarChart>, Res<ChartInk>),
    layout: Option<Res<NightLayout>>,
    screen: OnScreen,
    mut names: Query<(&StarName, &mut Node, &mut Text, &mut TextColor)>,
) {
    let shown = gaze.chart();
    let canvas = screen.size.0.as_vec2();
    let named = |name: &StarName| {
        let placed = &layout.as_ref().filter(|_| shown > 0.0)?.placed;
        let is_minor = |placed: &Placed| matches!(placed.sign, StarSign::Minor(_));
        let placed = if name.0 < MAJORS_PER_NIGHT {
            placed.get(name.0).filter(|placed| !is_minor(placed))
        } else {
            placed.get(chart.lit()?).filter(|placed| is_minor(placed))
        }?;
        Some((placed, name_at(placed, chart.lens()?, canvas)?))
    };
    for (name, mut node, mut text, mut colour) in &mut names {
        let named = named(name);
        show(&mut node, named.is_some());
        if let Some((placed, at)) = named {
            let at = screen.at(at);
            let wanted = Node {
                left: Val::Px(at.x - NAME_WIDTH / 2.0),
                top: Val::Px(at.y),
                ..node.clone()
            };
            node.set_if_neq(wanted);
            write(&mut text, &placed.title);
            colour.set_if_neq(TextColor(ink.gold.with_alpha(shown)));
        }
    }
}

/// Shows the panel about the Akstada that is picked, if one is.
pub(crate) fn tell_of_the_picked(
    game: Option<Res<GameWorld>>,
    chart: Res<StarChart>,
    figures: Res<StarFigures>,
    mut panels: Query<&mut Node, With<AkstadaPanel>>,
    mut texts: Query<(&PanelText, &mut Text)>,
) {
    let picked = game.zip(chart.akstada());
    for mut node in &mut panels {
        show(&mut node, picked.is_some());
    }
    let Some((game, akstada)) = picked else {
        return;
    };
    let figure = figures.0.major(akstada);
    for (part, mut text) in &mut texts {
        match part {
            PanelText::Title => write(&mut text, &figure.title),
            PanelText::Body => {
                let words = panel_words(&game.0.sky, akstada, &figure.note);
                write(&mut text, &words);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_says_how_long_it_has_been_up_and_no_more_than_its_shape() {
        let mut sky = Sky::new(7);
        let first = sky.majors()[0];
        let words = panel_words(&sky, first, "Broken open ring / missing crown star");
        let shape = "On the chart: broken open ring, missing crown star.";
        assert_eq!(words, format!("It was not up last night.\n\n{shape}"));
        // Until one has been up two nights running.
        while !sky.majors().iter().any(|&a| sky.streak(a) == 2) {
            sky.turn();
        }
        let again = sky.majors().iter().find(|&&a| sky.streak(a) == 2);
        let words = panel_words(&sky, *again.unwrap(), "Fox");
        assert!(words.starts_with("It has been up 2 nights running."));
        for akstada in Akstada::ALL {
            let note = &StarFigures::default().0.major(akstada).note.clone();
            let words = panel_words(&sky, akstada, note);
            for none in ["omen", "icon", "/", ";", "(", ".."] {
                assert!(!words.contains(none), "{words}");
            }
        }
    }
}
