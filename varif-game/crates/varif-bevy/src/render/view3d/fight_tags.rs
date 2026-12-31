//! A tag over each fighter on the ground: their name, their health and what
//! the last strikes at them came to ([`crate::render::fight::MarkText`]).
//!
//! The tags are bevy_ui at the window's own resolution, so they stay sharp
//! over the pixel canvas. They never take a tap: that goes to the ground.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::combat::{ActorKey, Standing};

use super::tactical::{canvas_point, FighterShape, TacticalView, CAPSULE_HEIGHT};
use crate::game::skirmish::Skirmish;
use crate::game::Mode;
use crate::render::camera::{
    fov_across, CanvasFit, CanvasGuard, CanvasSize, CanvasSubPixel, WorldCamera,
};
use crate::render::fight::{spawn_bar, spawn_marks, FightScreen};
use crate::render::hud::{INK, PANEL};

/// How far over a fighter's middle their tag hangs, in metres.
const TAG_LIFT: f32 = CAPSULE_HEIGHT / 2.0 + 0.25;

/// Logical pixels to a canvas pixel below which the tags leave the names to
/// the rows beneath: closer than that they would cover each other.
const NAMES_FROM: f32 = 1.5;

/// How near the window's edge a tag's foot may come, in logical pixels, so
/// that it stays in sight over a fighter at the top.
const TAG_MARGIN: Vec2 = Vec2::new(28.0, 32.0);

/// A fighter's tag.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FighterTag(pub ActorKey);

/// How high over a fighter's own place their tag hangs, in metres, when it is
/// not [`TAG_LIFT`].
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct OverHead(pub f32);

/// The name on a tag.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagName(pub ActorKey);

/// Points out the foe the view is held on ([`Skirmish::lock`]) by their name.
pub(crate) fn mark_the_locked(
    skirmish: Option<Res<Skirmish>>,
    mut names: Query<(&TagName, &mut TextColor, &mut BackgroundColor)>,
) {
    let lock = skirmish.and_then(|skirmish| skirmish.lock);
    for (name, mut ink, mut paper) in &mut names {
        let (wanted, behind) = if lock == Some(name.0) {
            (PANEL.with_alpha(1.0), INK)
        } else {
            (INK, PANEL)
        };
        ink.set_if_neq(TextColor(wanted));
        paper.set_if_neq(BackgroundColor(behind));
    }
}

/// How the canvas lies in the window.
#[derive(SystemParam)]
pub(crate) struct CanvasInWindow<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    cameras: Query<'w, 's, (&'static Transform, &'static Projection), With<WorldCamera>>,
    guard: Res<'w, CanvasGuard>,
    fit: Res<'w, CanvasFit>,
    size: Res<'w, CanvasSize>,
    slide: Res<'w, CanvasSubPixel>,
}

/// Hangs a tag over each fighter standing on the ground, and takes them down
/// with the fight.
pub(crate) fn hang_the_tags(
    mut commands: Commands,
    screen: Option<Res<FightScreen>>,
    view: Res<TacticalView>,
    canvas: CanvasInWindow,
    shapes: Query<(&FighterShape, &Transform, Option<&OverHead>), Without<WorldCamera>>,
    mut tags: Query<(Entity, &FighterTag, &mut Node), Without<TagName>>,
    mut names: Query<&mut Node, With<TagName>>,
) {
    let board = screen.as_ref().and_then(|s| s.board.as_ref());
    let board = board.filter(|b| b.origin.is_some());
    let (Some(board), Ok(window), Ok((camera, projection))) =
        (board, canvas.windows.single(), canvas.cameras.single())
    else {
        for (tag, ..) in &tags {
            commands.entity(tag).despawn();
        }
        return;
    };
    let scale = canvas.fit.scale as f32 / window.scale_factor();
    let offset = canvas.fit.offset.as_vec2() / window.scale_factor();
    let live = screen.as_ref().is_some_and(|screen| screen.live);
    let in_view = live || view.blend >= 1.0;
    // In first person the view is as wide as the player likes.
    let fov = fov_across(projection, canvas.size.0, *canvas.guard);
    for (tag, FighterTag(key), mut node) in &mut tags {
        let Some(token) = board.tokens.get(key) else {
            commands.entity(tag).despawn();
            continue;
        };
        let at = shapes
            .iter()
            .find(|(shape, ..)| shape.0 == *key)
            .map(|(_, at, over)| at.translation + Vec3::Y * over.map_or(TAG_LIFT, |over| over.0))
            .filter(|_| token.standing != Standing::Fled && in_view)
            .and_then(|over| {
                let ahead = camera.forward().dot(over - camera.translation);
                (ahead > 0.0).then(|| {
                    let (size, slide) = (canvas.size.0, canvas.slide.0);
                    canvas_point(over, size, slide, fov, camera) * scale + offset
                })
            })
            // Only one just off the edge is brought in: the rows tell of the
            // others.
            .filter(|at| {
                at.cmpge(-2.0 * TAG_MARGIN).all()
                    && at.cmple(window.size() + 2.0 * TAG_MARGIN).all()
            })
            .map(|at| at.clamp(TAG_MARGIN, (window.size() - TAG_MARGIN).max(TAG_MARGIN)));
        let display = if at.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let Some(at) = at else { continue };
        let (left, top) = (Val::Px(at.x), Val::Px(at.y));
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
    }
    let named = if scale < NAMES_FROM {
        Display::None
    } else {
        Display::Flex
    };
    for mut node in &mut names {
        if node.display != named {
            node.display = named;
        }
    }
    let hung: Vec<ActorKey> = tags.iter().map(|(_, tag, _)| tag.0).collect();
    for token in board.tokens.values().filter(|t| !hung.contains(&t.key)) {
        commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    display: Display::None,
                    ..default()
                },
                // Its middle over the fighter, its foot at their head.
                UiTransform::from_translation(Val2::percent(-50.0, -100.0)),
                GlobalZIndex(5),
                DespawnOnEnter(Mode::Title),
                FighterTag(token.key),
                Name::new("Fighter's tag"),
            ))
            .with_children(|tag| {
                tag.spawn((
                    Text::new(token.name.clone()),
                    TextFont::from_font_size(12.0),
                    TextLayout::no_wrap(),
                    TextColor(INK),
                    BackgroundColor(PANEL),
                    TagName(token.key),
                ));
                spawn_bar(tag, token, Val::Px(48.0), 7.0);
                spawn_marks(tag, token.key);
            });
    }
}
