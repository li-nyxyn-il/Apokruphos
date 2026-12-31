//! The fight panel's field and timelines: laying them out, sizing them and drawing them.

use super::*;
use crate::render::view3d::look::PointerMode;

/// What the top line says while a fight in real time is paused.
pub const PAUSED: &str = "Paused. Click someone to look at them. WASD, Q, E and the right button move the view. Space goes on.";

/// What it says after that when there is someone to tell what to do.
fn orders_line(world: &VarifWorld, screen: &FightScreen, skirmish: &Skirmish) -> String {
    if !anyone_to_tell(world) {
        return String::new();
    }
    let chosen = skirmish.chosen.zip(screen.board.as_ref());
    let who = chosen.map_or("all your people", |(key, board)| board.name(key));
    format!("\nOrders go to {who}. Right click a foe or the ground to send them there.")
}

/// What it says while the player has hold of someone.
fn grip_line(world: &VarifWorld, screen: &FightScreen) -> Option<String> {
    let grip = world.fight.as_ref()?.live.as_ref()?.grip?;
    let who = screen.board.as_ref()?.name(grip.of);
    Some(format!(
        "You have hold of {who}. Click to throw them down, hold the right button to make them give up, E to let go."
    ))
}

/// What one of the player's people has been told, beside their health.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderWords(pub ActorKey);

/// Writes what each has been told.
pub(super) fn draw_orders(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    mut words: Query<(&OrderWords, &mut Text)>,
) {
    let active = game.0.fight.as_ref();
    let live = active.and_then(|active| active.live.as_ref());
    for (OrderWords(key), mut text) in &mut words {
        let orders = live.and_then(|live| Some(live.bodies.get(key)?.orders));
        let foe = orders.and_then(|orders| orders.strike);
        let wanted = match foe.zip(screen.board.as_ref()) {
            Some((foe, board)) => format!("Goes for {}", board.name(foe)),
            None => orders.map_or("", |orders| orders.style.label()).into(),
        };
        if text.0 != wanted {
            text.0 = wanted;
        }
    }
}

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
                        spawn_bar(t, token, Val::Percent(100.0), 5.0);
                        spawn_marks(t, token.key);
                    });
            }
        });
    }
    *built = Some(shape);
}

/// The boxes of the party's rows and of the foes', apart from each other.
pub(super) type RowBoxes<'w, 's> = Query<
    'w,
    's,
    (Entity, Option<&'static Children>, Has<FoeBox>),
    Or<(With<TimelineBox>, With<FoeBox>)>,
>;

/// What the rows were last laid out for: whether in real time, and for whom.
type RowsBuilt = (bool, Vec<(ActorKey, String)>);

/// Lays out a row for each fighter: the party's, the player first, with a
/// timeline after their health, and the foes'.
pub(super) fn build_rows(
    mut commands: Commands,
    screen: Res<FightScreen>,
    mut built: Local<Option<RowsBuilt>>,
    boxes: RowBoxes,
) {
    let Some(board) = &screen.board else {
        return;
    };
    let tokens = board.tokens.values();
    let shape = tokens.clone().map(|t| (t.key, t.name.clone())).collect();
    let shape = (screen.live, shape);
    if built.as_ref() == Some(&shape) && boxes.iter().all(|(_, c, _)| c.is_some()) {
        return;
    }
    let (mut party, foes): (Vec<&Token>, Vec<&Token>) = tokens.partition(|t| t.side == Side::PARTY);
    party.sort_by_key(|t| !t.player);
    for (rows, children, for_foes) in &boxes {
        for child in children.into_iter().flatten() {
            commands.entity(*child).despawn();
        }
        commands.entity(rows).with_children(|rows| {
            if for_foes {
                foes.iter().for_each(|foe| spawn_health(rows, foe));
                return;
            }
            for token in &party {
                rows.spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(3.0),
                        align_items: AlignItems::Center,
                        padding: UiRect::all(Val::Px(2.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    TimelineRow(token.key),
                ))
                .with_children(|row| {
                    spawn_health(row, token);
                    if screen.live && !token.player {
                        row.spawn((
                            Text::new(""),
                            TextFont::from_font_size(12.0),
                            TextLayout::no_wrap(),
                            TextColor(INK),
                            OrderWords(token.key),
                        ));
                    }
                    // Nothing is planned in real time.
                    let steps = if screen.live { 0 } else { STEPS };
                    for n in 0..steps {
                        row.spawn((
                            Node {
                                width: Val::Px(48.0),
                                min_width: Val::Px(0.0),
                                height: Val::Px(22.0),
                                overflow: Overflow::clip(),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            BackgroundColor(SLOT),
                            TimelineSlot(token.key, n),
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
    *built = Some(shape);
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
    skirmish: Option<Res<Skirmish>>,
    mut rows: Query<(&TimelineRow, &mut BackgroundColor), Without<TimelineSlot>>,
    mut slots: SlotNodes,
    mut texts: Query<&mut Text>,
) {
    let Some(active) = game.0.fight.as_ref() else {
        return;
    };
    let fight = &active.fight;
    let planning = !screen.playing() && !screen.live;
    let told = skirmish.map_or_else(Vec::new, |skirmish| skirmish.told(active));
    for (TimelineRow(key), mut colour) in &mut rows {
        let chosen = planning && book.selected == Some(*key);
        let wanted = if chosen || told.contains(key) {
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
        // Every line of this second, short of covering a small window.
        let keep = lines.len().saturating_sub(beat.lines.len().clamp(2, 4));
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
    if screen.live {
        let keep = screen.log.len().saturating_sub(2);
        return warning.unwrap_or_default() + &screen.log[keep..].join(" ");
    }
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
    (skirmish, pointer): (Option<Res<Skirmish>>, Option<Res<PointerMode>>),
    mut texts: Query<&mut Text, With<FightStatus>>,
) {
    let live = Moment::of(&game.0, &screen) == Moment::Live;
    let paused = skirmish.filter(|skirmish| skirmish.paused);
    let looking = pointer.is_some_and(|pointer| *pointer == PointerMode::Look);
    let line = match (live, paused) {
        (true, Some(skirmish)) => PAUSED.to_string() + &orders_line(&game.0, &screen, &skirmish),
        (true, None) if !looking => "Click to take hold of your weapon.".to_string(),
        _ => grip_line(&game.0, &screen).unwrap_or_else(|| status_line(&game.0, &screen, &book)),
    };
    for mut text in &mut texts {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
}
