//! The fight panel's field and timelines: laying them out, sizing them and drawing them.

use super::*;

/// What a laid-out field was built for: the fight, its size and its
/// fighters.
pub(super) type FieldShape = (u32, u32, u32, Vec<ActorKey>);

/// Lays out the cells and tokens of a new field.
pub(super) fn build_field(
    mut commands: Commands,
    screen: Res<FightScreen>,
    mut built: Local<Option<FieldShape>>,
    boxes: Query<(Entity, Option<&Children>), With<FieldBox>>,
) {
    let Some(board) = &screen.board else {
        return;
    };
    let shape = (
        board.fight,
        board.width,
        board.height,
        board.tokens.keys().copied().collect::<Vec<_>>(),
    );
    if built.as_ref() == Some(&shape) && boxes.iter().all(|(_, c)| c.is_some()) {
        return;
    }
    let (w, h) = (board.width.max(1) as f32, board.height.max(1) as f32);
    for (field, children) in &boxes {
        for child in children.into_iter().flatten() {
            commands.entity(*child).despawn();
        }
        commands.entity(field).with_children(|field| {
            for y in 0..board.height as i32 {
                for x in 0..board.width as i32 {
                    field.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Percent(x as f32 * 100.0 / w),
                            top: Val::Percent(y as f32 * 100.0 / h),
                            width: Val::Percent(100.0 / w * 0.94),
                            height: Val::Percent(100.0 / h * 0.94),
                            ..default()
                        },
                        BackgroundColor(GROUND),
                        FieldCell(Cell::new(x, y)),
                    ));
                }
            }
            for token in board.tokens.values() {
                let ink = if token.side == Side::PARTY {
                    PARTY_INK
                } else {
                    FOE_INK
                };
                let initials: String = token.name.chars().take(2).collect();
                field
                    .spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            width: Val::Percent(100.0 / w * 0.8),
                            height: Val::Percent(100.0 / h * 0.8),
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::SpaceBetween,
                            border_radius: BorderRadius::all(Val::Percent(50.0)),
                            ..default()
                        },
                        BackgroundColor(ink),
                        FieldToken(token.key),
                    ))
                    .with_children(|t| {
                        t.spawn((
                            Text::new(initials),
                            TextFont::from_font_size(12.0),
                            TextColor(INK),
                        ));
                        t.spawn((
                            Node {
                                width: Val::Percent(100.0),
                                height: Val::Percent(12.0),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.3, 0.85, 0.35)),
                            HealthBar(token.key),
                        ));
                    });
            }
        });
    }
    *built = Some(shape);
}

/// Lays out a timeline row for each party fighter.
pub(super) fn build_timelines(
    mut commands: Commands,
    screen: Res<FightScreen>,
    mut built: Local<Option<Vec<ActorKey>>>,
    boxes: Query<(Entity, Option<&Children>), With<TimelineBox>>,
) {
    let Some(board) = &screen.board else {
        return;
    };
    let keys: Vec<ActorKey> = board
        .tokens
        .values()
        .filter(|t| t.side == Side::PARTY)
        .map(|t| t.key)
        .collect();
    if built.as_ref() == Some(&keys) {
        return;
    }
    for (rows, children) in &boxes {
        for child in children.into_iter().flatten() {
            commands.entity(*child).despawn();
        }
        commands.entity(rows).with_children(|rows| {
            for key in &keys {
                let name = board.name(*key).to_string();
                rows.spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(3.0),
                        align_items: AlignItems::Center,
                        padding: UiRect::all(Val::Px(2.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    TimelineRow(*key),
                ))
                .with_children(|row| {
                    row.spawn((
                        Node {
                            width: Val::Px(72.0),
                            ..default()
                        },
                        children![(
                            Text::new(name),
                            TextFont::from_font_size(14.0),
                            TextColor(INK),
                        )],
                    ));
                    for n in 0..STEPS {
                        row.spawn((
                            Node {
                                width: Val::Px(48.0),
                                height: Val::Px(22.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            BackgroundColor(SLOT),
                            TimelineSlot(*key, n),
                            children![(
                                Text::new(""),
                                TextFont::from_font_size(12.0),
                                TextColor(INK),
                            )],
                        ));
                    }
                });
            }
        });
    }
    *built = Some(keys);
}

/// The size of the field box in logical pixels: as large as fits in the
/// window's width and a little over half its height, cells kept square.
pub fn field_size(window: Vec2, width: u32, height: u32) -> Vec2 {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let cell = (window.x * 0.96 / w).min(window.y * 0.55 / h).max(4.0);
    Vec2::new(cell * w, cell * h)
}

pub(super) fn size_field(
    screen: Res<FightScreen>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut boxes: Query<&mut Node, With<FieldBox>>,
) {
    let (Some(board), Ok(window)) = (&screen.board, windows.single()) else {
        return;
    };
    let size = field_size(window.size(), board.width, board.height);
    for mut node in &mut boxes {
        let (width, height) = (Val::Px(size.x), Val::Px(size.y));
        if node.width != width || node.height != height {
            node.width = width;
            node.height = height;
        }
    }
}

/// How a cell shows while planning: walls and exits, the chosen fighter's
/// range bands, and the party's planned paths. The 2D field colours it
/// ([`cell_colour`]); the 3D ground's overlay picks a swatch for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CellLook {
    Wall,
    ChosenPath,
    Path,
    Engaged,
    Exit,
    Near,
    Far,
    Ground,
}

/// How `cell` shows, with the chosen fighter at `chosen` and the planned
/// `paths` (true for the chosen fighter's own).
pub fn cell_look(
    board: &Board,
    cell: Cell,
    chosen: Option<Cell>,
    paths: &BTreeMap<Cell, bool>,
) -> CellLook {
    if board.blocked.contains(&cell) {
        return CellLook::Wall;
    }
    match paths.get(&cell) {
        Some(true) => return CellLook::ChosenPath,
        Some(false) => return CellLook::Path,
        None => {}
    }
    let band = chosen.map(|from| (from == cell, RangeBand::between(from, cell)));
    match band {
        Some((false, RangeBand::Engaged)) => CellLook::Engaged,
        _ if board.exits.contains(&cell) => CellLook::Exit,
        Some((_, RangeBand::Near)) => CellLook::Near,
        Some((_, RangeBand::Far)) => CellLook::Far,
        _ => CellLook::Ground,
    }
}

/// The 2D field's colour for a cell ([`cell_look`]).
pub fn cell_colour(
    board: &Board,
    cell: Cell,
    chosen: Option<Cell>,
    paths: &BTreeMap<Cell, bool>,
) -> Color {
    match cell_look(board, cell, chosen, paths) {
        CellLook::Wall => WALL,
        CellLook::ChosenPath => CHOSEN_PATH,
        CellLook::Path => PATH,
        CellLook::Engaged => ENGAGED,
        CellLook::Exit => EXIT,
        CellLook::Near => NEAR,
        CellLook::Far => FAR,
        CellLook::Ground => GROUND,
    }
}

/// The planned paths and the chosen fighter's cell, while planning.
pub fn planning_marks(
    world: &VarifWorld,
    screen: &FightScreen,
    book: &PlanBook,
) -> (BTreeMap<Cell, bool>, Option<Cell>) {
    let mut paths: BTreeMap<Cell, bool> = BTreeMap::new();
    let fight = world.fight.as_ref().map(|a| &a.fight);
    let (Some(board), Some(fight), false) = (&screen.board, fight, screen.playing()) else {
        return (paths, None);
    };
    for key in party(fight) {
        let mine = book.selected == Some(key);
        for cell in book.path(fight, key) {
            let entry = paths.entry(cell).or_insert(mine);
            *entry |= mine;
        }
    }
    let chosen = book
        .selected
        .and_then(|key| board.tokens.get(&key))
        .map(|t| t.cell);
    (paths, chosen)
}

/// Where a token stands now, in cells: its cell, or part way along the
/// current beat's moves.
pub fn token_at(screen: &FightScreen, token: &Token) -> Vec2 {
    match screen.queue.front().and_then(|b| b.moves.get(&token.key)) {
        Some(cells) => position(token.cell, cells, screen.t),
        None => Vec2::new(token.cell.x as f32, token.cell.y as f32),
    }
}

/// The fighters' tokens on the field, apart from its cells.
pub(super) type TokenNodes<'w, 's> = Query<
    'w,
    's,
    (
        &'static FieldToken,
        &'static mut Node,
        &'static mut BackgroundColor,
    ),
    Without<FieldCell>,
>;

pub(super) fn draw_field(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    book: Res<PlanBook>,
    mut cells: Query<(&FieldCell, &mut BackgroundColor), Without<FieldToken>>,
    mut tokens: TokenNodes,
    mut bars: Query<(&HealthBar, &mut Node), Without<FieldToken>>,
) {
    let Some(board) = &screen.board else {
        return;
    };
    let planning = !screen.playing() && game.0.fight.is_some();
    let (paths, chosen) = planning_marks(&game.0, &screen, &book);
    for (FieldCell(cell), mut colour) in &mut cells {
        let wanted = cell_colour(board, *cell, chosen, &paths);
        if colour.0 != wanted {
            colour.0 = wanted;
        }
    }
    let (w, h) = (board.width.max(1) as f32, board.height.max(1) as f32);
    for (FieldToken(key), mut node, mut colour) in &mut tokens {
        let Some(token) = board.tokens.get(key) else {
            node.display = Display::None;
            continue;
        };
        let at = token_at(&screen, token);
        // The token sits in the middle of its cell, at 80% of it.
        let left = Val::Percent((at.x + 0.1) * 100.0 / w);
        let top = Val::Percent((at.y + 0.1) * 100.0 / h);
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
        let display = if token.standing == Standing::Fled {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
        let base = if token.side == Side::PARTY {
            PARTY_INK
        } else {
            FOE_INK
        };
        let wanted = match token.standing {
            Standing::Up if planning && book.selected == Some(*key) => Color::srgb(0.55, 0.8, 1.0),
            // Held by the naming.
            Standing::Up if token.bound => Color::srgb(0.62, 0.45, 0.85),
            Standing::Up => base,
            _ => base.with_alpha(0.35),
        };
        if colour.0 != wanted {
            colour.0 = wanted;
        }
    }
    for (HealthBar(key), mut node) in &mut bars {
        let share = board.tokens.get(key).map_or(0.0, |t| {
            t.health.min(t.max_health) as f32 / t.max_health.max(1) as f32
        });
        let width = Val::Percent(share * 100.0);
        if node.width != width {
            node.width = width;
        }
    }
}

/// The timelines' slots, with the text inside each, apart from the rows.
pub(super) type SlotNodes<'w, 's> = Query<
    'w,
    's,
    (
        &'static TimelineSlot,
        &'static mut BackgroundColor,
        &'static Children,
    ),
    Without<TimelineRow>,
>;

pub(super) fn draw_timelines(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    book: Res<PlanBook>,
    mut rows: Query<(&TimelineRow, &mut BackgroundColor), Without<TimelineSlot>>,
    mut slots: SlotNodes,
    mut texts: Query<&mut Text>,
) {
    let Some(fight) = game.0.fight.as_ref().map(|a| &a.fight) else {
        return;
    };
    let planning = !screen.playing();
    for (TimelineRow(key), mut colour) in &mut rows {
        let wanted = if planning && book.selected == Some(*key) {
            CHOSEN_ROW
        } else {
            Color::NONE
        };
        if colour.0 != wanted {
            colour.0 = wanted;
        }
    }
    let mut lines: BTreeMap<ActorKey, [Option<Order>; STEPS]> = BTreeMap::new();
    for (TimelineSlot(key, n), mut colour, children) in &mut slots {
        let line = lines
            .entry(*key)
            .or_insert_with(|| book.timeline(fight, *key));
        let order = if planning { line[*n] } else { None };
        let wanted = if order.is_some() { SLOT_FILLED } else { SLOT };
        if colour.0 != wanted {
            colour.0 = wanted;
        }
        for child in children {
            if let Ok(mut text) = texts.get_mut(*child) {
                let label = order_label(order);
                if text.0 != label {
                    text.0 = label.to_string();
                }
            }
        }
    }
}

/// What the line along the top says.
pub fn status_line(world: &VarifWorld, screen: &FightScreen, book: &PlanBook) -> String {
    if let Some(beat) = screen.queue.front() {
        let mut lines: Vec<&str> = screen.log.iter().map(String::as_str).collect();
        lines.extend(beat.lines.iter().map(String::as_str));
        let keep = lines.len().saturating_sub(2);
        return format!(
            "Round {}, second {} of {STEPS}. {}",
            beat.round,
            beat.n,
            lines[keep..].join(" ")
        );
    }
    let Some(active) = &world.fight else {
        return screen.log.last().cloned().unwrap_or_default();
    };
    if let Some(due) = fate_due(world) {
        if let Some(warning) = world.fate_warning() {
            return format!("{warning} Choose it again if you mean it.");
        }
        let name = screen.board.as_ref().map_or("?", |b| b.name(due));
        let barred = if spared_by_the_story(world) {
            format!(" Kill: \u{201c}{NOT_BY_YOU}\u{201d}")
        } else {
            String::new()
        };
        return format!("The fight is won. What becomes of {name}?{barred}");
    }
    if let Some(note) = &book.note {
        return note.clone();
    }
    let who = book
        .selected
        .and_then(|key| screen.board.as_ref().map(|b| b.name(key).to_string()))
        .unwrap_or_default();
    let warning = world.kill_warning().map(|warning| warning + " ");
    format!(
        "{}Round {}. {who}: tap a cell to move, a foe to strike. Go when all are ready.",
        warning.unwrap_or_default(),
        active.fight.round
    )
}

pub(super) fn draw_status(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    book: Res<PlanBook>,
    mut texts: Query<&mut Text, With<FightStatus>>,
) {
    let line = status_line(&game.0, &screen, &book);
    for mut text in &mut texts {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
}
