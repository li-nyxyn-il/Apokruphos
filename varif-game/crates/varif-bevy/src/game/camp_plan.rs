//! The outline of a camp on the ground, before the player agrees to it (plan
//! track T2). Make camp shows it, the walking keys shift it, and it is pitched
//! or put away. The world hears nothing until then.

use bevy::prelude::*;
use varif_core::{plan_camp_toward, CampLayout, World as VarifWorld, WorldCell, PITCH_REACH};

use super::level::{ActiveBubble, WorldGround};
use super::travel::HudNote;
use super::GameWorld;

/// What the HUD says while the outline shows.
pub const OUTLINE_NOTE: &str =
    "There is room here. Shift the outline with the walking keys, then pitch the camp.";

/// The outline showing, if one is.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct CampPlan(Option<Outline>);

#[derive(Clone, Debug, PartialEq)]
struct Outline {
    /// Where the party stands. When it moves, the outline goes.
    party: WorldCell,
    /// How far the player has shifted it, in cells, x east and y south.
    shift: Vec2,
    /// The cell its first fire was last laid toward.
    toward: WorldCell,
    layout: CampLayout,
}

impl CampPlan {
    pub fn is_showing(&self) -> bool {
        self.0.is_some()
    }

    /// The camp outlined.
    pub fn layout(&self) -> Option<&CampLayout> {
        self.0.as_ref().map(|outline| &outline.layout)
    }

    /// Shows `layout`, found for a party at `party`.
    pub fn show(&mut self, party: WorldCell, layout: CampLayout, note: &mut HudNote) {
        self.0 = Some(Outline {
            party,
            shift: Vec2::ZERO,
            toward: party,
            layout,
        });
        note.0 = Some(OUTLINE_NOTE.to_string());
    }

    /// Shifts it by `motion` cells, no farther than the party can pitch.
    pub fn shift(&mut self, motion: Vec2) {
        if let Some(outline) = &mut self.0 {
            let most = Vec2::splat(PITCH_REACH as f32);
            outline.shift = (outline.shift + motion).clamp(-most, most);
        }
    }

    /// Takes the outline away, with what the HUD says of it, and gives the
    /// camp it showed.
    pub fn put_away(&mut self, note: &mut HudNote) -> Option<CampLayout> {
        if note.0.as_deref() == Some(OUTLINE_NOTE) {
            note.0 = None;
        }
        self.0.take().map(|outline| outline.layout)
    }
}

/// Whether an outline still makes sense: the party stands where it did, free
/// to pitch a camp.
fn still_stands(outline: &Outline, world: &VarifWorld, bubble: Option<&ActiveBubble>) -> bool {
    bubble.and_then(ActiveBubble::party_cell) == Some(outline.party)
        && world.may_camp().is_ok()
        && world.fight.is_none()
        && world.conversation.is_none()
}

/// Lays the outline again where it has been shifted to, and puts it away
/// when the party goes on to something else.
pub(crate) fn follow_the_outline(
    game: Res<GameWorld>,
    ground: Option<Res<WorldGround>>,
    bubble: Option<Res<ActiveBubble>>,
    mut plan: ResMut<CampPlan>,
    mut note: ResMut<HudNote>,
) {
    let Some(outline) = &plan.0 else {
        return;
    };
    if !still_stands(outline, &game.0, bubble.as_deref()) {
        plan.put_away(&mut note);
        return;
    }
    let shift = outline.shift.round().as_ivec2();
    let toward = outline.party.offset(shift.x, shift.y);
    let (true, Some(ground)) = (toward != outline.toward, ground) else {
        return;
    };
    let laid = plan_camp_toward(&game.0, &ground.gen, Some(outline.party), Some(toward));
    if let Some(outline) = &mut plan.0 {
        outline.toward = toward;
        if let Ok(layout) = laid {
            outline.layout = layout;
        }
    }
}
