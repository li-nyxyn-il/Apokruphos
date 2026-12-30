//! Lets the window be minimised on DirectX 12, which closes the game without
//! this.
//!
//! Before Bevy 0.20 gives a window's surface a new size, it drops what still
//! points at the old one: the [`ViewTarget`] of each camera that draws to the
//! window (`cleanup_view_targets_for_resize`). It finds them by their
//! [`ExtractedCamera`]. A minimised window has no size, and Bevy takes the
//! `ExtractedCamera` off a camera whose target has none, but leaves its
//! `ViewTarget`. So that one is missed, and DX12 will not resize a surface
//! while anything points at it: "ResizeBuffers failed", "window is in use",
//! and Bevy quits.
//!
//! This drops the `ViewTarget` of every view that is no longer a camera's.
//! Bevy gives the camera a new one when the window is back. Take this out
//! once Bevy does the same.

use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::view::window::create_surfaces;
use bevy::render::view::ViewTarget;
use bevy::render::{Render, RenderApp, RenderSystems};

/// Drops what a minimised window's cameras still hold of its surface. Added
/// after Bevy's plugins, which make the render app.
pub struct MinimiseDx12FixPlugin;

impl Plugin for MinimiseDx12FixPlugin {
    fn build(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.add_systems(
            Render,
            drop_stale_view_targets
                .in_set(RenderSystems::PrepareViews)
                .before(create_surfaces),
        );
    }
}

fn drop_stale_view_targets(
    mut commands: Commands,
    stale: Query<Entity, (With<ViewTarget>, Without<ExtractedCamera>)>,
) {
    for entity in &stale {
        commands.entity(entity).remove::<ViewTarget>();
    }
}
