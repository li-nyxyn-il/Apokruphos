//! Everyone's health in a fight, and what each strike came to.
//!
//! - **Rows.** Each of the party has a name, a bar and a number at the head
//!   of their timeline, the player first; the foes have the same in a list
//!   beside them. The rows show whichever way the field is drawn.
//! - **Marks.** When a strike lands or goes wide, the one it was aimed at is
//!   marked with what it came to ([`Blow`]) for [`MARK_SECONDS`]. The 2D
//!   field hangs the marks over its tokens, the 3D ground over the fighters
//!   ([`crate::render::view3d::fight_tags`]).

use super::*;

/// The colours, from the locked palette: Lace Black, Zenith Blue, Cloak
/// Bright, Star Gold, Star Red and Ivory. PLACEHOLDER choices.
pub(crate) const TRACK: Color = Color::srgb_u8(0x17, 0x17, 0x18);
const PARTY_BAR: Color = Color::srgb_u8(0x45, 0x6E, 0xC0);
const FOE_BAR: Color = Color::srgb_u8(0xCC, 0x1D, 0x19);
const DEALT: Color = Color::srgb_u8(0xD6, 0xAA, 0x5C);
pub const TAKEN: Color = Color::srgb_u8(0xE8, 0x1F, 0x1F);
const NO_HARM: Color = Color::srgb_u8(0xEB, 0xEA, 0xDC);

/// How wide a fighter's name and health are, where there is room.
pub(super) const HEALTH_WIDTH: f32 = 140.0;

/// How many marks a fighter shows at once, the newest at the bottom.
const MARKS_SHOWN: usize = 3;

/// A health bar's track, which its [`HealthBar`] fills.
#[derive(Component)]
pub struct HealthTrack;

/// The words beside a health bar: the number, or how the fighter left.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HealthWords(pub ActorKey);

/// The line under it in a fight with spirits ([`Token::haunting`]).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HauntingWords(pub ActorKey);

/// The box the foes' rows are laid out in.
#[derive(Component)]
pub struct FoeBox;

/// Where the `.1`th mark over a fighter shows.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkText(pub ActorKey, pub usize);

/// The number beside a fighter's bar, or how they left the fight.
pub fn health_words(token: &Token) -> String {
    match token.standing {
        Standing::Up => format!("{}/{}", token.health, token.max_health),
        Standing::Downed => "Down".into(),
        Standing::Fled => "Fled".into(),
        Standing::Yielded => "Gave up".into(),
    }
}

/// Spawns a health bar for `token`, `width` across and `height` high.
pub fn spawn_bar(parent: &mut ChildSpawnerCommands, token: &Token, width: Val, height: f32) {
    let fill = if token.side == Side::PARTY {
        PARTY_BAR
    } else {
        FOE_BAR
    };
    parent
        .spawn((
            Node {
                width,
                height: Val::Px(height),
                flex_shrink: 0.0,
                padding: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(TRACK),
            HealthTrack,
        ))
        .with_child((
            Node {
                height: Val::Percent(100.0),
                ..default()
            },
            BackgroundColor(fill),
            HealthBar(token.key),
        ));
}

/// Spawns `token`'s name over their bar and its number.
pub(super) fn spawn_health(parent: &mut ChildSpawnerCommands, token: &Token) {
    let name = if token.player {
        format!("You ({})", token.name)
    } else {
        token.name.clone()
    };
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            width: Val::Px(HEALTH_WIDTH),
            min_width: Val::Px(104.0),
            row_gap: Val::Px(2.0),
            overflow: Overflow::clip(),
            ..default()
        })
        .with_children(|column| {
            column.spawn((
                Text::new(name),
                TextFont::from_font_size(13.0),
                TextLayout::no_wrap(),
                TextColor(INK),
            ));
            column
                .spawn(Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(5.0),
                    ..default()
                })
                .with_children(|line| {
                    spawn_bar(line, token, Val::Percent(50.0), 9.0);
                    line.spawn((
                        Text::new(health_words(token)),
                        TextFont::from_font_size(12.0),
                        TextLayout::no_wrap(),
                        TextColor(INK),
                        HealthWords(token.key),
                    ));
                });
            column.spawn((
                Node {
                    display: Display::None,
                    ..default()
                },
                Text::new(""),
                TextFont::from_font_size(11.0),
                TextLayout::no_wrap(),
                TextColor(INK),
                HauntingWords(token.key),
            ));
        });
}

/// Spawns the marks that show over `key`, above the parent's top edge.
pub fn spawn_marks(parent: &mut ChildSpawnerCommands, key: ActorKey) {
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Percent(100.0),
                left: Val::Percent(50.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                ..default()
            },
            UiTransform::from_translation(Val2::percent(-50.0, 0.0)),
            // Over the other fighters, not only this one.
            GlobalZIndex(11),
        ))
        .with_children(|marks| {
            for n in 0..MARKS_SHOWN {
                marks.spawn((
                    Node {
                        display: Display::None,
                        padding: UiRect::axes(Val::Px(4.0), Val::Px(0.0)),
                        ..default()
                    },
                    Text::new(""),
                    TextFont::from_font_size(14.0),
                    TextLayout::no_wrap(),
                    TextColor(INK),
                    BackgroundColor(PANEL),
                    MarkText(key, n),
                ));
            }
        });
}

/// Fills the bars and writes the numbers.
pub(super) fn draw_health(
    screen: Res<FightScreen>,
    mut bars: Query<(&HealthBar, &mut Node), Without<HauntingWords>>,
    mut words: Query<(&HealthWords, &mut Text), Without<HauntingWords>>,
    mut haunting: Query<(&HauntingWords, &mut Text, &mut Node)>,
) {
    let Some(board) = &screen.board else {
        return;
    };
    for (HealthBar(key), mut node) in &mut bars {
        let share = board.tokens.get(key).map_or(0.0, |t| {
            t.health.min(t.max_health) as f32 / t.max_health.max(1) as f32
        });
        let width = Val::Percent(share * 100.0);
        if node.width != width {
            node.width = width;
        }
    }
    for (HauntingWords(key), mut text, mut node) in &mut haunting {
        let wanted = board.tokens.get(key).map_or("", |t| &t.haunting);
        let display = match wanted {
            "" => Display::None,
            _ => Display::Flex,
        };
        if node.display != display {
            node.display = display;
        }
        if text.0 != wanted {
            text.0 = wanted.to_string();
        }
    }
    for (HealthWords(key), mut text) in &mut words {
        let wanted = board.tokens.get(key).map(health_words).unwrap_or_default();
        if text.0 != wanted {
            text.0 = wanted;
        }
    }
}

/// Shows the marks over whoever was struck at: gold for harm done to a foe,
/// red for harm to the party, and small and pale for a strike that did none.
pub(super) fn draw_marks(
    screen: Res<FightScreen>,
    mut texts: Query<(
        &MarkText,
        &mut Node,
        &mut Text,
        &mut TextFont,
        &mut TextColor,
    )>,
) {
    for (MarkText(key, n), mut node, mut text, mut font, mut colour) in &mut texts {
        let mine = screen.marks.iter().filter(|m| m.target == *key);
        let skip = mine.clone().count().saturating_sub(MARKS_SHOWN);
        let mark = mine.skip(skip).nth(*n);
        let display = if mark.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let Some(mark) = mark else { continue };
        let words = mark.blow.words();
        if text.0 == words {
            continue;
        }
        text.0 = words;
        let party = screen.board.as_ref().and_then(|b| b.tokens.get(key));
        let party = party.is_some_and(|t| t.side == Side::PARTY);
        let (size, ink) = match (mark.blow.harms(), party) {
            (true, true) => (22.0, TAKEN),
            (true, false) => (22.0, DEALT),
            (false, _) => (15.0, NO_HARM),
        };
        *font = TextFont::from_font_size(size);
        colour.0 = ink;
    }
}
