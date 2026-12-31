//! Turning taps and clicks on the fight panel into commands.

use super::*;
use crate::game::skirmish;
use varif_core::combat::live::Tell;

/// The cell under `point` in a field box centred on `centre` and `size`
/// across (both in physical pixels), if any.
pub fn cell_at(centre: Vec2, size: Vec2, width: u32, height: u32, point: Vec2) -> Option<Cell> {
    if size.x <= 0.0 || size.y <= 0.0 {
        return None;
    }
    let local = point - (centre - size / 2.0);
    if local.x < 0.0 || local.y < 0.0 || local.x >= size.x || local.y >= size.y {
        return None;
    }
    let x = (local.x / size.x * width as f32).floor() as i32;
    let y = (local.y / size.y * height as f32).floor() as i32;
    Some(Cell::new(x, y))
}

/// Where a tap can land on the fight screen: the window, the panel's
/// buttons and the field.
#[derive(SystemParam)]
pub(super) struct FightHitBoxes<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    buttons: Query<
        'w,
        's,
        (
            &'static FightButton,
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
        ),
    >,
    fields: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), With<FieldBox>>,
    rows: Query<
        'w,
        's,
        (
            &'static TimelineRow,
            &'static ComputedNode,
            &'static UiGlobalTransform,
        ),
    >,
}

/// What a press sends on: commands, what was refused, and pages to open.
#[derive(SystemParam)]
pub(super) struct FightOut<'w> {
    commands: MessageWriter<'w, GameCommand>,
    refused: MessageWriter<'w, CommandRefused>,
    actions: MessageWriter<'w, HudAction>,
}

/// A tap presses a button, or plans on the field. In real time one on a row
/// chooses whom the player's orders go to: them, or all by the player's own.
pub(super) fn press_fight(
    mut gestures: MessageReader<PointerGesture>,
    game: Res<GameWorld>,
    mut screen: ResMut<FightScreen>,
    mut book: ResMut<PlanBook>,
    mut skirmish: Option<ResMut<Skirmish>>,
    hit_boxes: FightHitBoxes,
    out: FightOut,
) {
    let FightOut {
        mut commands,
        mut refused,
        mut actions,
    } = out;
    let FightHitBoxes {
        windows,
        buttons,
        fields,
        rows,
    } = hit_boxes;
    let Ok(window) = windows.single() else {
        gestures.clear();
        return;
    };
    if screen.board.is_none() {
        gestures.clear();
        return;
    }
    for gesture in gestures.read() {
        let PointerGesture::Tap { at } = gesture else {
            continue;
        };
        let point = *at * window.scale_factor();
        let moment = Moment::of(&game.0, &screen);
        let pressed = buttons
            .iter()
            .find(|(button, node, transform, visible)| {
                visible.get()
                    && button.shows(moment, &game.0)
                    && node.contains_point(**transform, point)
            })
            .map(|(button, ..)| *button);
        if let (Moment::Live, Some(skirmish)) = (moment, skirmish.as_mut()) {
            match pressed {
                Some(FightButton::LetGo) => skirmish.call_off(),
                Some(FightButton::ChangeWeapon) => {
                    skirmish::change_weapon(&game.0, &mut commands, &mut refused);
                }
                Some(FightButton::Open(page)) => {
                    actions.write(page);
                }
                Some(FightButton::Tell(style)) => skirmish.tell(Tell::Fight(style)),
                Some(_) => {}
                None => {
                    let row = rows
                        .iter()
                        .find(|(_, node, transform)| node.contains_point(**transform, point));
                    if let Some((TimelineRow(key), ..)) = row {
                        let own = player_of(&game.0) == Some(*key);
                        skirmish.chosen = (!own).then_some(*key);
                    }
                }
            }
            if !matches!(pressed, Some(FightButton::Pay)) {
                continue;
            }
        }
        if let Some(button) = pressed {
            press(button, &game.0, &mut screen, &mut book, &mut commands);
            continue;
        }
        let Some(fight) = game.0.fight.as_ref().map(|a| &a.fight) else {
            continue;
        };
        if moment != Moment::Planning {
            continue;
        }
        for (node, transform) in &fields {
            if let Some(cell) = cell_at(
                transform.translation,
                node.size(),
                fight.grid.width,
                fight.grid.height,
                point,
            ) {
                book.tap(fight, cell);
            }
        }
    }
}

/// The player's own fighter in a fight in real time.
fn player_of(world: &VarifWorld) -> Option<ActorKey> {
    world.fight.as_ref()?.live.as_ref()?.player
}

/// What a button does.
pub fn press(
    button: FightButton,
    world: &VarifWorld,
    screen: &mut FightScreen,
    book: &mut PlanBook,
    commands: &mut MessageWriter<GameCommand>,
) {
    if let Some(command) = press_command(button, world, screen, book) {
        commands.write(GameCommand(command));
    }
}

/// What a button does to the screen and the plans, and the command it
/// sends, if any.
pub fn press_command(
    button: FightButton,
    world: &VarifWorld,
    screen: &mut FightScreen,
    book: &mut PlanBook,
) -> Option<Command> {
    match button {
        FightButton::Skip => {
            screen.skip();
            return None;
        }
        FightButton::Faster => {
            screen.speed = (screen.speed + 1) % SPEEDS.len();
            return None;
        }
        _ => {}
    }
    let fight = &world.fight.as_ref()?.fight;
    match button {
        FightButton::Defend => book.push(fight, &[Order::Defend]),
        FightButton::Hold => book.push(fight, &[Order::Hold]),
        FightButton::Flee => book.push(fight, &[Order::Flee]),
        FightButton::Yield => book.push(fight, &[Order::Yield]),
        FightButton::Ward => book.push(fight, &[Order::Ward]),
        FightButton::CallName => {
            book.calling = !book.calling;
            book.rite = false;
            book.note = book
                .calling
                .then(|| "Tap a companion to call their name and ward them.".into());
        }
        FightButton::Rite => {
            book.calling = false;
            book.rite = !book.rite;
            book.note = book
                .rite
                .then(|| "Tap a spirit to speak a rite at it.".into());
        }
        FightButton::Dismount => {
            let mounted = book
                .selected
                .and_then(|key| fight.fighter(key))
                .is_some_and(|f| f.ridden().is_some());
            if mounted {
                book.push(fight, &[Order::Dismount]);
            } else {
                book.note = Some("They ride nothing.".into());
            }
        }
        FightButton::Undo => book.undo(),
        FightButton::Clear => book.clear(),
        FightButton::Go => {
            return Some(Command::SubmitPlans {
                plans: book.plans(fight),
            })
        }
        FightButton::Auto => return Some(Command::AutoResolve),
        FightButton::Pay => return Some(Command::PayBloodPrice),
        // The words beside the button already say why.
        FightButton::Fate(Fate::Kill) if spared_by_the_story(world) => {}
        FightButton::Fate(fate) => {
            return fate_due(world).map(|fighter| Command::ChooseFate { fighter, fate });
        }
        FightButton::LetGo
        | FightButton::Tell(_)
        | FightButton::ChangeWeapon
        | FightButton::Open(_)
        | FightButton::Skip
        | FightButton::Faster => {}
    }
    None
}
