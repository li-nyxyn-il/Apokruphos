//! The trade screen: a merchant's goods beside the party's, with both
//! purses, how prices stand here, and what the merchant's regard adds or
//! takes off ([`varif_core::World::trade_view`]). Asking a merchant "Show me
//! what you have." opens it. The player makes up a deal with the plus and
//! minus buttons and closes it in one go.
//!
//! Without a merchant it is the party's packs, opened with I or the HUD's
//! button. On either page something can be left behind for good.
//!
//! While it is open it has the keys and the pointer to itself, and the clock
//! waits ([`crate::game::travel::PackOpen`], [`super::journal`]).
//!
//! PLACEHOLDER styling: plain text on a dark page, in the journal's colours.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::combat::Weapon;
use varif_core::text::person_name;
use varif_core::trade::{regard_words, DEAL_MINUTES};
use varif_core::{
    arms, trade_book, Command, EquipSlot, Event, Offer, PersonId, TradeView, World as VarifWorld,
    HORSE, OX,
};

use super::hud::{BlocksTaps, BUTTON, INK};
use super::journal::{PageScroll, DIM, PAGE};
use crate::game::travel::{HudNote, PackOpen, PackPage};
use crate::game::{CoreEvent, GameCommand, GameSet, GameWorld, Mode};
use crate::input::PageGesture;

/// The widest the page runs, in logical pixels. PLACEHOLDER.
const PAGE_WIDTH: f32 = 900.0;
/// The narrowest one side gets before the two stack. PLACEHOLDER.
const SIDE_WIDTH: f32 = 300.0;
/// A button nothing would come of pressing. PLACEHOLDER.
const SPENT: Color = Color::srgb(0.12, 0.1, 0.09);

/// What the player is making up: how many of each good to buy and to sell,
/// by key, and what they have been asked about leaving behind.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Deal {
    buy: BTreeMap<String, u32>,
    sell: BTreeMap<String, u32>,
    leaving: Option<String>,
    /// Whose worn things the packs page shows; the player's when `None`.
    wearer: Option<PersonId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Buy,
    Sell,
}

/// A button on the screen and what it does.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub enum TradeButton {
    Close,
    /// One more, or one fewer, of the good with this key in the deal.
    More(Way, String),
    Fewer(Way, String),
    /// Leave one behind. The first press asks, the second does it.
    Leave(String),
    /// Show what this one of the party wears.
    Wearer(PersonId),
    /// Put this on whoever is shown, in place of what is there.
    Wear(String, EquipSlot),
    /// Take off what is worn there.
    TakeOff(EquipSlot),
    /// Close the deal.
    Strike,
}

/// The whole screen.
#[derive(Component)]
pub struct TradePanel;

/// What is on it, written out again whenever it changes.
#[derive(Component)]
struct TradeTop;

#[derive(Component)]
#[require(PageScroll)]
struct TradeGoods;

#[derive(Component)]
struct TradeFoot;

/// One thing on one side: its name, what is said of it, and its buttons.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Row {
    /// What the item is called in the pack, or the good's label.
    item: String,
    name: String,
    note: String,
    /// The way it moves in the deal, its key, how many are in the deal and
    /// how many could be.
    deal: Option<(Way, String, u32, u32)>,
    /// Whether one can be left behind.
    leave: bool,
    /// Where one could be put on, or, for something worn, where it is.
    slot: Option<EquipSlot>,
}

/// What one of the party wears.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Worn {
    /// Everyone in the party, by name.
    party: Vec<(PersonId, String)>,
    who: PersonId,
    rows: Vec<Row>,
}

/// Everything the screen says.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Page {
    title: String,
    /// The purses, the weight, the merchant's regard, or why they are shut.
    notes: Vec<String>,
    /// The merchant's side, when they are trading.
    wares: Option<Vec<Row>>,
    /// What is worn, on the party's own page.
    worn: Option<Worn>,
    pack: Vec<Row>,
    leaving: Option<String>,
    /// What the deal comes to, and whether there is one to close.
    total: Option<(String, bool)>,
}

impl Deal {
    fn side(&self, way: Way) -> &BTreeMap<String, u32> {
        match way {
            Way::Buy => &self.buy,
            Way::Sell => &self.sell,
        }
    }

    fn count(&self, way: Way, good: &str) -> u32 {
        self.side(way).get(good).copied().unwrap_or(0)
    }

    fn set(&mut self, way: Way, good: &str, count: u32) {
        let side = match way {
            Way::Buy => &mut self.buy,
            Way::Sell => &mut self.sell,
        };
        if count == 0 {
            side.remove(good);
        } else {
            side.insert(good.to_string(), count);
        }
    }

    /// Takes out of the deal what the merchant or the party no longer has.
    fn settle(&mut self, view: Option<&TradeView>) {
        for way in [Way::Buy, Way::Sell] {
            for (good, count) in self.side(way).clone() {
                let most = view.map_or(0, |view| most(view, way, &good));
                self.set(way, &good, count.min(most));
            }
        }
    }

    /// What the deal costs less what it brings in, in copper.
    fn price(&self, view: &TradeView) -> i64 {
        let cost: i64 = view
            .wares
            .iter()
            .map(|ware| i64::from(ware.price) * i64::from(self.count(Way::Buy, &ware.good)))
            .sum();
        let worth: i64 = view
            .pack
            .iter()
            .filter_map(|line| match &line.offer {
                Offer::Pays { good, price } => {
                    Some(i64::from(*price) * i64::from(self.count(Way::Sell, good)))
                }
                _ => None,
            })
            .sum();
        cost - worth
    }

    /// The weight the party would carry after the deal, from `load` now.
    fn load_after(&self, load: u32) -> u32 {
        let weighs = |side: &BTreeMap<String, u32>| {
            side.iter().fold(0u32, |sum, (key, count)| {
                let one = trade_book().good(key).map_or(0, |good| good.item.load());
                sum.saturating_add(one.saturating_mul(*count))
            })
        };
        load.saturating_add(weighs(&self.buy))
            .saturating_sub(weighs(&self.sell))
    }
}

/// How many of `good` could be bought, or sold.
fn most(view: &TradeView, way: Way, good: &str) -> u32 {
    match way {
        Way::Buy => view
            .wares
            .iter()
            .find(|ware| ware.good == good)
            .map_or(0, |ware| ware.left),
        Way::Sell => view
            .pack
            .iter()
            .find(|line| matches!(&line.offer, Offer::Pays { good: key, .. } if key == good))
            .map_or(0, |line| line.count),
    }
}

/// What the screen says for `open` in `world`.
fn page(world: &VarifWorld, open: PackPage, deal: &Deal) -> Page {
    let (load, limit) = (world.party_load(), world.party_load_limit());
    let after = deal.load_after(load);
    let mut weight = format!("Your packs weigh {load} of {limit}");
    if after != load {
        weight += &format!(", and {after} after this deal");
    }
    weight.push('.');
    if after > limit {
        weight += " That is too much to set off with.";
    }
    let own = || -> Vec<Row> {
        let animals = world.party_animals(HORSE).chain(world.party_animals(OX));
        let animals = animals.map(|animal| Row {
            name: animal.name.clone(),
            note: match animal.mob.as_str() {
                HORSE => "a horse, walks with you".to_string(),
                _ => "an ox, walks with you".to_string(),
            },
            item: animal.name.clone(),
            leave: true,
            ..Row::default()
        });
        let pack = world.party_pack();
        pack.into_iter()
            .map(|line| Row {
                note: if line.story {
                    "part of a story".to_string()
                } else {
                    let weight = format!("weighs {}", line.load);
                    with_weapon(weight, line.weapon)
                },
                name: counted(&line.name, line.count),
                item: line.name,
                leave: !line.story,
                // Nothing changes hands at a stall but goods.
                slot: line.slot.filter(|_| open == PackPage::Own),
                ..Row::default()
            })
            .chain(animals)
            .collect()
    };
    let purse = world.party_purse();
    let PackPage::Stall(person) = open else {
        return Page {
            title: "Your packs".to_string(),
            notes: [format!("Your purse: {purse} copper."), weight]
                .into_iter()
                .chain(world.stores().lines())
                .collect(),
            wares: None,
            worn: worn(world, deal.wearer),
            pack: own(),
            leaving: deal.leaving.clone(),
            total: None,
        };
    };
    let name = person_name(world, person);
    let view = match world.trade_view(person) {
        Ok(view) => view,
        Err(why) => {
            return Page {
                title: name.to_string(),
                notes: vec![format!("{name} is not trading: {why}."), weight],
                wares: None,
                worn: None,
                pack: own(),
                leaving: deal.leaving.clone(),
                total: None,
            }
        }
    };
    let mut notes = vec![format!(
        "Your purse: {purse} copper. Theirs: {} copper.",
        view.merchant_purse
    )];
    notes.push(weight);
    notes.extend(regard_words(name, view.regard));
    let wares = view
        .wares
        .iter()
        .map(|ware| Row {
            item: ware.label.clone(),
            name: ware.label.clone(),
            note: with_weapon(
                format!(
                    "{} copper, {}, {} left",
                    ware.price,
                    ware.here.in_words(),
                    ware.left
                ),
                trade_book()
                    .good(&ware.good)
                    .and_then(|good| good.item.weapon()),
            ),
            deal: Some((
                Way::Buy,
                ware.good.clone(),
                deal.count(Way::Buy, &ware.good),
                ware.left,
            )),
            ..Row::default()
        })
        .collect();
    let pack = view
        .pack
        .iter()
        .map(|line| Row {
            item: line.name.clone(),
            name: counted(&line.name, line.count),
            note: line.offer.to_string(),
            deal: match &line.offer {
                Offer::Pays { good, .. } => Some((
                    Way::Sell,
                    good.clone(),
                    deal.count(Way::Sell, good),
                    line.count,
                )),
                _ => None,
            },
            leave: line.packed && line.offer != Offer::NotForSale,
            slot: None,
        })
        .collect();
    let price = deal.price(&view);
    let some = !(deal.buy.is_empty() && deal.sell.is_empty());
    let total = match price {
        _ if !some => "Nothing in the deal yet.".to_string(),
        0 => "An even trade.".to_string(),
        cost if cost > i64::from(purse) => {
            format!("You pay {cost} copper, more than you have.")
        }
        cost if cost > 0 => format!("You pay {cost} copper."),
        worth if -worth > i64::from(view.merchant_purse) => {
            format!("You get {} copper, more than they have.", -worth)
        }
        worth => format!("You get {} copper.", -worth),
    };
    let affordable = price <= i64::from(purse) && -price <= i64::from(view.merchant_purse);
    Page {
        title: name.to_string(),
        notes,
        wares: Some(wares),
        worn: None,
        pack,
        leaving: deal.leaving.clone(),
        total: Some((total, some && affordable)),
    }
}

/// What `who` of the party wears, or the player when they are not in it.
fn worn(world: &VarifWorld, who: Option<PersonId>) -> Option<Worn> {
    let party = world.party_ids();
    let who = who.filter(|id| party.contains(id)).or(world.player_id())?;
    let sheet = world.person(who)?.sheet.as_ref()?;
    let on = |slot| Some((slot, sheet.in_slot(slot)?));
    Some(Worn {
        rows: EquipSlot::ALL
            .into_iter()
            .filter_map(on)
            .map(|(slot, item)| Row {
                item: item.name.clone(),
                name: item.name.clone(),
                note: with_weapon(slot.name().to_string(), item.weapon()),
                slot: Some(slot),
                ..Row::default()
            })
            .collect(),
        party: party
            .into_iter()
            .map(|id| (id, person_name(world, id).to_string()))
            .collect(),
        who,
    })
}

fn with_weapon(note: String, weapon: Option<Weapon>) -> String {
    match weapon {
        Some(weapon) => format!("{note}. {}", weapon.words()),
        None => note,
    }
}

fn counted(name: &str, count: u32) -> String {
    match count {
        1 => name.to_string(),
        _ => format!("{name} x{count}"),
    }
}

/// The trade screen and the party's packs.
pub struct TradePlugin;

impl Plugin for TradePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PackOpen>()
            .init_resource::<HudNote>()
            .init_resource::<Deal>()
            .add_message::<PageGesture>()
            .add_systems(
                OnExit(Mode::Title),
                spawn_screen.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                press_trade_buttons
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                follow_the_trade
                    .in_set(GameSet::Sync)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                show_screen
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

/// Opens the merchant's page when they show what they have or say why not,
/// starts a new deal once one is closed or the page changes, and keeps the
/// deal to what both sides still have.
fn follow_the_trade(
    game: Res<GameWorld>,
    mut events: MessageReader<CoreEvent>,
    mut open: ResMut<PackOpen>,
    mut deal: ResMut<Deal>,
) {
    for CoreEvent(event) in events.read() {
        match event {
            Event::WaresShown { person } | Event::StallShut { person, .. } => {
                open.0 = Some(PackPage::Stall(*person));
            }
            Event::Traded { .. } => {
                deal.set_if_neq(Deal::default());
            }
            _ => {}
        }
    }
    if open.is_changed() {
        deal.set_if_neq(Deal::default());
    } else if game.is_changed() {
        let view = match open.0 {
            Some(PackPage::Stall(person)) => game.0.trade_view(person).ok(),
            _ => None,
        };
        let mut settled = deal.clone();
        settled.settle(view.as_ref());
        deal.set_if_neq(settled);
    }
}

/// What a tap on the screen can change.
#[derive(SystemParam)]
struct TradeOut<'w> {
    open: ResMut<'w, PackOpen>,
    deal: ResMut<'w, Deal>,
    commands: MessageWriter<'w, GameCommand>,
}

fn press_trade_buttons(
    mut gestures: MessageReader<PageGesture>,
    game: Res<GameWorld>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(
        &TradeButton,
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
    )>,
    goods: Query<(&ComputedNode, &UiGlobalTransform), With<TradeGoods>>,
    out: TradeOut,
) {
    let TradeOut {
        mut open,
        mut deal,
        mut commands,
    } = out;
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    for gesture in gestures.read() {
        let (PageGesture::Tap { at }, Some(shown)) = (gesture, open.0) else {
            continue;
        };
        let point = *at * scale;
        // A button scrolled out of sight is still laid out, under the top or
        // the foot of the page.
        let in_goods = goods
            .iter()
            .any(|(node, transform)| node.contains_point(*transform, point));
        let pressed = buttons.iter().find(|(button, node, transform, visible)| {
            let scrolls = !matches!(button, TradeButton::Close | TradeButton::Strike);
            visible.get() && scrolls == in_goods && node.contains_point(**transform, point)
        });
        let button = pressed.map(|(button, ..)| button.clone());
        let mut next = deal.clone();
        let asked = next.leaving.take();
        match button {
            None => {}
            Some(TradeButton::Close) => open.0 = None,
            Some(TradeButton::More(way, good)) => {
                let most = match shown {
                    PackPage::Stall(person) => game
                        .0
                        .trade_view(person)
                        .map_or(0, |view| most(&view, way, &good)),
                    PackPage::Own => 0,
                };
                let count = next.count(way, &good).saturating_add(1).min(most);
                next.set(way, &good, count);
            }
            Some(TradeButton::Fewer(way, good)) => {
                let count = next.count(way, &good).saturating_sub(1);
                next.set(way, &good, count);
            }
            Some(TradeButton::Leave(item)) if asked.as_ref() == Some(&item) => {
                commands.write(GameCommand(Command::Drop { item, count: 1 }));
            }
            Some(TradeButton::Leave(item)) => next.leaving = Some(item),
            Some(TradeButton::Wearer(who)) => next.wearer = Some(who),
            Some(TradeButton::Wear(item, slot)) => {
                if let Some(worn) = worn(&game.0, next.wearer) {
                    let who = Some(worn.who);
                    if worn.rows.iter().any(|row| row.slot == Some(slot)) {
                        commands.write(GameCommand(Command::Unequip { slot, who }));
                    }
                    commands.write(GameCommand(Command::Equip { item, slot, who }));
                }
            }
            Some(TradeButton::TakeOff(slot)) => {
                let who = worn(&game.0, next.wearer).map(|worn| worn.who);
                commands.write(GameCommand(Command::Unequip { slot, who }));
            }
            Some(TradeButton::Strike) => {
                if let (PackPage::Stall(person), Page { total, .. }) =
                    (shown, page(&game.0, shown, &next))
                {
                    if total.is_some_and(|(_, ready)| ready) {
                        commands.write(GameCommand(Command::Trade {
                            person,
                            buy: next.buy.clone(),
                            sell: next.sell.clone(),
                        }));
                    }
                }
            }
        }
        deal.set_if_neq(next);
    }
}

fn words(text: impl Into<String>, size: f32, colour: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont::from_font_size(size),
        TextColor(colour),
    )
}

fn button(button: TradeButton, label: impl Into<String>, live: bool) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(12.0), Val::Px(9.0)),
            justify_content: JustifyContent::Center,
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(if live { BUTTON } else { SPENT }),
        button,
        children![words(label, 16.0, if live { INK } else { DIM })],
    )
}

/// The screen's frame, hidden until it is opened. The goods scroll between a
/// top and a foot that stay put.
fn spawn_screen(mut commands: Commands) {
    let part = Node {
        width: Val::Percent(100.0),
        max_width: Val::Px(PAGE_WIDTH),
        flex_shrink: 0.0,
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(4.0),
        ..default()
    };
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            right: Val::Px(0.0),
            top: Val::Px(0.0),
            bottom: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(8.0),
            // Clear of the dev menu's button, as the journal is.
            padding: UiRect::all(Val::Px(12.0)).with_top(Val::Px(30.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PAGE),
        GlobalZIndex(20),
        TradePanel,
        BlocksTaps,
        Name::new("Trade screen"),
        children![
            (part.clone(), TradeTop),
            (
                Node {
                    flex_direction: FlexDirection::Row,
                    flex_wrap: FlexWrap::Wrap,
                    align_content: AlignContent::FlexStart,
                    align_items: AlignItems::FlexStart,
                    column_gap: Val::Px(24.0),
                    row_gap: Val::Px(16.0),
                    // The height left over, however much there is.
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    overflow: Overflow::scroll_y(),
                    ..part.clone()
                },
                ScrollPosition::default(),
                TradeGoods,
            ),
            (part, TradeFoot),
        ],
    ));
}

fn spawn_side(parent: &mut ChildSpawnerCommands, title: &str, rows: &[Row], leaving: Option<&str>) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            flex_basis: Val::Px(SIDE_WIDTH),
            min_width: Val::Px(0.0),
            row_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|side| {
            side.spawn(words(title, 14.0, DIM));
            if rows.is_empty() {
                side.spawn(words("Nothing.", 16.0, INK));
            }
            for row in rows {
                let wear = row.slot.map(|slot| {
                    let hand = arms::HANDS.contains(&slot);
                    let label = if hand { "Hold" } else { "Wear" };
                    (TradeButton::Wear(row.item.clone(), slot), label)
                });
                spawn_row(side, row, leaving, wear);
            }
        });
}

/// What one of the party wears, under a button for each of them.
fn spawn_worn(parent: &mut ChildSpawnerCommands, worn: &Worn) {
    let side = Node {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        flex_basis: Val::Px(SIDE_WIDTH),
        min_width: Val::Px(0.0),
        row_gap: Val::Px(8.0),
        ..default()
    };
    let names = Node {
        flex_wrap: FlexWrap::Wrap,
        column_gap: Val::Px(6.0),
        row_gap: Val::Px(6.0),
        ..default()
    };
    parent.spawn(side).with_children(|side| {
        side.spawn(words("Worn by", 14.0, DIM));
        side.spawn(names).with_children(|names| {
            for (id, name) in &worn.party {
                let shown = *id == worn.who;
                names.spawn(button(TradeButton::Wearer(*id), name.clone(), shown));
            }
        });
        if worn.rows.is_empty() {
            side.spawn(words("Nothing.", 16.0, INK));
        }
        for row in &worn.rows {
            let off = row.slot.map(TradeButton::TakeOff);
            spawn_row(side, row, None, off.map(|off| (off, "Take off")));
        }
    });
}

fn spawn_row(
    side: &mut ChildSpawnerCommands,
    row: &Row,
    leaving: Option<&str>,
    wear: Option<(TradeButton, &str)>,
) {
    let line = Node {
        column_gap: Val::Px(6.0),
        align_items: AlignItems::Center,
        flex_shrink: 0.0,
        ..default()
    };
    side.spawn(line).with_children(|line| {
        line.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            children![
                words(row.name.clone(), 16.0, INK),
                words(row.note.clone(), 13.0, DIM),
            ],
        ));
        if let Some((press, label)) = wear {
            line.spawn(button(press, label, true));
        }
        if row.leave {
            let sure = leaving == Some(row.item.as_str());
            let label = if sure { "For good?" } else { "Leave 1" };
            line.spawn(button(TradeButton::Leave(row.item.clone()), label, true));
        }
        if let Some((way, good, count, most)) = &row.deal {
            let fewer = TradeButton::Fewer(*way, good.clone());
            line.spawn(button(fewer, "-", *count > 0));
            line.spawn((
                Node {
                    min_width: Val::Px(22.0),
                    justify_content: JustifyContent::Center,
                    flex_shrink: 0.0,
                    ..default()
                },
                children![words(count.to_string(), 16.0, INK)],
            ));
            let more = TradeButton::More(*way, good.clone());
            line.spawn(button(more, "+", count < most));
        }
    });
}

/// The screen's panel and its three parts.
#[derive(SystemParam)]
struct TradeNodes<'w, 's> {
    added: Query<'w, 's, (), Added<TradePanel>>,
    panels: Query<'w, 's, &'static mut Node, With<TradePanel>>,
    top: Query<'w, 's, Entity, With<TradeTop>>,
    goods: Query<'w, 's, (Entity, &'static mut ScrollPosition), With<TradeGoods>>,
    foot: Query<'w, 's, Entity, With<TradeFoot>>,
}

/// Shows the open page, and writes it out again when what it says changes.
fn show_screen(
    mut commands: Commands,
    game: Res<GameWorld>,
    open: Res<PackOpen>,
    deal: Res<Deal>,
    note: Res<HudNote>,
    mut shown: Local<Option<(Page, Option<String>)>>,
    nodes: TradeNodes,
) {
    let TradeNodes {
        added,
        mut panels,
        top,
        mut goods,
        foot,
    } = nodes;
    let new = !added.is_empty();
    if open.is_changed() || new {
        let display = match open.0 {
            Some(_) => Display::Flex,
            None => Display::None,
        };
        for mut node in &mut panels {
            node.display = display;
        }
        for (_, mut scroll) in &mut goods {
            scroll.0 = Vec2::ZERO;
        }
    }
    if new {
        *shown = None;
    }
    let Some(which) = open.0 else {
        return;
    };
    let changed = open.is_changed() || game.is_changed() || deal.is_changed() || note.is_changed();
    if !changed && shown.is_some() {
        return;
    }
    let next = (page(&game.0, which, &deal), note.0.clone());
    if shown.as_ref() == Some(&next) {
        return;
    }
    let (page, refusal) = &next;
    for top in &top {
        let mut top = commands.entity(top);
        top.despawn_related::<Children>().with_children(|top| {
            top.spawn((
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![
                    words(page.title.clone(), 24.0, INK),
                    button(TradeButton::Close, "Close", true),
                ],
            ));
            for note in page.notes.iter().chain(refusal) {
                top.spawn(words(note.clone(), 14.0, INK));
            }
        });
    }
    let leaving = page.leaving.as_deref();
    for (goods, _) in &goods {
        let mut goods = commands.entity(goods);
        goods.despawn_related::<Children>().with_children(|goods| {
            if let Some(wares) = &page.wares {
                spawn_side(goods, "For sale", wares, leaving);
            }
            if let Some(worn) = &page.worn {
                spawn_worn(goods, worn);
            }
            spawn_side(goods, "In your packs", &page.pack, leaving);
        });
    }
    for foot in &foot {
        let mut foot = commands.entity(foot);
        foot.despawn_related::<Children>().with_children(|foot| {
            if let Some((total, ready)) = &page.total {
                foot.spawn(words(total.clone(), 16.0, INK));
                let label = format!("Close the deal ({DEAL_MINUTES} minutes)");
                foot.spawn(button(TradeButton::Strike, label, *ready));
            }
        });
    }
    *shown = Some(next);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::game::travel::HudAction;
    use crate::render::camera::ScreenCamera;
    use crate::render::hud::HudButton;
    use crate::{InsertWorld, VarifGamePlugins, View};
    use bevy::camera::{CameraPlugin, RenderTargetInfo};
    use bevy::image::ImagePlugin;
    use bevy::input::InputPlugin;
    use bevy::text::TextPlugin;
    use bevy::time::TimeUpdateStrategy;
    use bevy::ui::UiPlugin;
    use bevy::window::WindowResolution;
    use std::time::Duration;
    use varif_core::sandbox::stand_before;
    use varif_core::{Item, ItemType, TimeMode};

    /// The player beside Syla at ten in the morning, with `copper` coins and
    /// two metal bars.
    fn beside_syla(copper: u32) -> (VarifWorld, PersonId) {
        let mut world = crate::game::testing::first_leg();
        world.hour = 10;
        let syla = world.person_by_key("syla").unwrap();
        stand_before(&mut world, syla);
        let player = world.player_id().unwrap();
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        sheet.inventory.clear();
        sheet.carry(Item::supply(ItemType::Copper, copper));
        let mut metal = trade_book().good("metal").unwrap().item.clone();
        metal.count = 2;
        sheet.carry(metal);
        (world, syla)
    }

    fn deal(buy: &[(&str, u32)], sell: &[(&str, u32)]) -> Deal {
        let side = |list: &[(&str, u32)]| list.iter().map(|(k, n)| (k.to_string(), *n)).collect();
        Deal {
            buy: side(buy),
            sell: side(sell),
            ..Deal::default()
        }
    }

    fn row<'a>(rows: &'a [Row], item: &str) -> &'a Row {
        rows.iter().find(|row| row.item == item).unwrap()
    }

    #[test]
    fn the_page_says_the_purses_the_weight_the_prices_and_the_total() {
        let (world, syla) = beside_syla(500);
        let view = world.trade_view(syla).unwrap();
        let timber = view.wares.iter().find(|w| w.good == "timber").unwrap();
        let both = page(
            &world,
            PackPage::Stall(syla),
            &deal(&[("timber", 1)], &[("metal", 1)]),
        );
        assert_eq!(both.title, "Syla");
        assert_eq!(
            both.notes[..2],
            [
                format!(
                    "Your purse: 500 copper. Theirs: {} copper.",
                    view.merchant_purse
                ),
                format!(
                    "Your packs weigh 30 of {}, and 120 after this deal. \
                     That is too much to set off with.",
                    world.party_load_limit()
                ),
            ]
        );
        let wares = both.wares.unwrap();
        assert_eq!(
            row(&wares, &timber.label).note,
            format!("{} copper, cheap here, {} left", timber.price, timber.left)
        );
        let metal = row(&both.pack, "Metal Bar");
        assert_eq!(metal.name, "Metal Bar x2");
        let Some(Offer::Pays { price, .. }) = view
            .pack
            .iter()
            .find(|line| line.name == "Metal Bar")
            .map(|line| line.offer.clone())
        else {
            panic!("Syla deals in metal");
        };
        assert_eq!(metal.note, format!("pays {price} each"));
        let pays = timber.price - price;
        assert_eq!(both.total, Some((format!("You pay {pays} copper."), true)));

        let none = page(&world, PackPage::Stall(syla), &Deal::default());
        assert_eq!(
            none.total,
            Some(("Nothing in the deal yet.".to_string(), false))
        );
        let (poor, _) = beside_syla(1);
        let (words, ready) = page(&poor, PackPage::Stall(syla), &deal(&[("timber", 1)], &[]))
            .total
            .unwrap();
        assert!(words.ends_with("more than you have.") && !ready, "{words}");
    }

    /// At night the page gives the reason, and things can still be put down.
    #[test]
    fn a_shut_stall_shows_why() {
        let (mut world, syla) = beside_syla(5);
        world.hour = 21;
        let shut = page(&world, PackPage::Stall(syla), &Deal::default());
        assert!(shut.notes[0].contains("shut until morning"), "{shut:?}");
        assert!(shut.wares.is_none() && shut.total.is_none());
        assert!(row(&shut.pack, "Metal Bar").leave);
    }

    /// The whole game past the title in a window `width` wide, with the real
    /// interface layout and no renderer.
    pub(crate) fn laid_out_app(world: VarifWorld, width: u32, view: View) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            (InputPlugin, bevy::picking::DefaultPickingPlugins),
            WindowPlugin {
                primary_window: Some(Window {
                    resolution: WindowResolution::new(width, 640).with_scale_factor_override(1.0),
                    ..default()
                }),
                ..default()
            },
            TransformPlugin,
            ImagePlugin::default(),
            bevy::mesh::MeshPlugin,
            CameraPlugin,
            TextPlugin,
            UiPlugin,
        ))
        .init_asset::<StandardMaterial>()
        .init_asset::<TextureAtlasLayout>()
        .add_plugins(VarifGamePlugins { view })
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )))
        .insert_world(world);
        app.finish();
        app.cleanup();
        app.update();
        // The renderer would tell the camera how big the window is.
        let world = app.world_mut();
        let mut camera = world
            .query_filtered::<&mut Camera, With<ScreenCamera>>()
            .single_mut(world)
            .unwrap();
        camera.computed.target_info = Some(RenderTargetInfo {
            physical_size: UVec2::new(width, 640),
            scale_factor: 1.0,
        });
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        run(&mut app, 4);
        app
    }

    fn trade_app(world: VarifWorld, width: u32) -> App {
        laid_out_app(world, width, View::TwoD)
    }

    fn run(app: &mut App, frames: usize) {
        for _ in 0..frames {
            app.update();
        }
    }

    fn core(app: &App) -> &VarifWorld {
        &app.world().resource::<GameWorld>().0
    }

    fn open_page(app: &App) -> Option<PackPage> {
        app.world().resource::<PackOpen>().0
    }

    fn send(app: &mut App, command: Command) {
        app.world_mut().write_message(GameCommand(command));
        run(app, 3);
    }

    /// Talks to `person` and asks to see what they have.
    fn ask_for_wares(app: &mut App, person: PersonId) {
        send(app, Command::Interact { person });
        let options = core(app).dialogue_options(person);
        let line = options
            .iter()
            .position(|option| option.text == "Show me what you have.")
            .unwrap();
        send(app, Command::Say { line });
        assert_eq!(open_page(app), Some(PackPage::Stall(person)));
    }

    /// Where `wanted` was laid out, in logical pixels.
    fn rect_of(app: &mut App, wanted: &TradeButton) -> Rect {
        let world = app.world_mut();
        world
            .query::<(&TradeButton, &ComputedNode, &UiGlobalTransform)>()
            .iter(world)
            .find(|(button, ..)| *button == wanted)
            .map(|(_, node, at)| Rect::from_center_size(at.translation, node.size))
            .unwrap_or_else(|| panic!("no button {wanted:?}"))
    }

    fn goods_rect(app: &mut App) -> Rect {
        let world = app.world_mut();
        let (node, at) = world
            .query_filtered::<(&ComputedNode, &UiGlobalTransform), With<TradeGoods>>()
            .single(world)
            .unwrap();
        Rect::from_center_size(at.translation, node.size)
    }

    /// Scrolls to `button` if it has to, and taps it.
    fn press(app: &mut App, button: TradeButton) {
        let goods = goods_rect(app);
        let scrolls = !matches!(button, TradeButton::Close | TradeButton::Strike);
        let mut rect = rect_of(app, &button);
        if scrolls && !goods.contains(rect.center()) {
            let by = rect.center().y - goods.center().y;
            app.world_mut().write_message(PageGesture::Scroll { by });
            run(app, 2);
            rect = rect_of(app, &button);
        }
        app.world_mut()
            .write_message(PageGesture::Tap { at: rect.center() });
        run(app, 3);
    }

    #[test]
    fn a_deal_is_made_up_and_closed_with_the_buttons() {
        let (world, syla) = beside_syla(500);
        let mut app = trade_app(world, 800);
        assert_eq!(open_page(&app), None);
        ask_for_wares(&mut app, syla);
        let timber = || "timber".to_string();
        press(&mut app, TradeButton::More(Way::Buy, timber()));
        press(&mut app, TradeButton::More(Way::Sell, "metal".into()));
        press(&mut app, TradeButton::More(Way::Sell, "metal".into()));
        // There are only two to sell.
        press(&mut app, TradeButton::More(Way::Sell, "metal".into()));
        press(&mut app, TradeButton::Fewer(Way::Sell, "metal".into()));
        assert_eq!(
            *app.world().resource::<Deal>(),
            deal(&[("timber", 1)], &[("metal", 1)])
        );
        let before = core(&app).absolute_minute();
        press(&mut app, TradeButton::Strike);
        let pack = core(&app).party_pack();
        let count = |name: &str| pack.iter().find(|l| l.name == name).map_or(0, |l| l.count);
        assert_eq!((count("Timber Log"), count("Metal Bar")), (1, 1));
        assert_eq!(
            core(&app).absolute_minute(),
            before + u64::from(DEAL_MINUTES)
        );
        assert_eq!(*app.world().resource::<Deal>(), Deal::default());
        assert_eq!(open_page(&app), Some(PackPage::Stall(syla)));

        press(&mut app, TradeButton::Close);
        assert_eq!(open_page(&app), None);
        assert_eq!(core(&app).conversation, Some(syla), "back to the talk");
    }

    /// At 360 pixels the two sides stack, and nothing runs off the page.
    #[test]
    fn it_fits_a_narrow_window() {
        let (world, syla) = beside_syla(500);
        for (width, stacked) in [(360, true), (800, false)] {
            let mut app = trade_app(world.clone(), width);
            ask_for_wares(&mut app, syla);
            let window = Rect::new(0.0, 0.0, width as f32, 640.0);
            let world = app.world_mut();
            let mut laid_out = 0;
            let panel = world
                .query_filtered::<Entity, With<TradePanel>>()
                .single(world)
                .unwrap();
            let mut nodes = world.query::<(&ComputedNode, &UiGlobalTransform)>();
            let mut below = vec![panel];
            while let Some(entity) = below.pop() {
                if let Some(children) = world.get::<Children>(entity) {
                    below.extend(children.iter());
                }
                let (node, at) = nodes.get(world, entity).unwrap();
                let rect = Rect::from_center_size(at.translation, node.size);
                assert!(
                    rect.min.x >= window.min.x && rect.max.x <= window.max.x + 0.5,
                    "{rect:?} at {width}"
                );
                laid_out += u32::from(node.size.x > 0.0);
            }
            assert!(laid_out > 40, "{laid_out}");
            for fixed in [TradeButton::Close, TradeButton::Strike] {
                let rect = rect_of(&mut app, &fixed);
                assert!(rect.min.y >= 0.0 && rect.max.y <= 640.0, "{rect:?}");
            }
            let ware = rect_of(&mut app, &TradeButton::More(Way::Buy, "timber".into()));
            let mine = rect_of(&mut app, &TradeButton::More(Way::Sell, "metal".into()));
            assert_eq!(mine.min.x < ware.max.x, stacked, "{width}");
            // Big enough for a finger.
            assert!(ware.width() >= 30.0 && ware.height() >= 30.0, "{ware:?}");
        }
    }

    /// The packs open without a merchant. Leaving something behind takes two
    /// presses on the same button.
    #[test]
    fn the_packs_open_anywhere_and_leaving_a_thing_asks_first() {
        let (world, _) = beside_syla(5);
        let mut app = trade_app(world, 360);
        app.world_mut().write_message(HudAction::Pack);
        run(&mut app, 3);
        assert_eq!(open_page(&app), Some(PackPage::Own));
        let world = app.world_mut();
        let bar = world
            .query::<(&HudButton, &Node)>()
            .iter(world)
            .filter(|(_, node)| node.display != Display::None)
            .count();
        assert_eq!(bar, 0, "the bar offers nothing behind the page");

        let leave = || TradeButton::Leave("Metal Bar".into());
        let load = core(&app).party_load();
        press(&mut app, leave());
        assert_eq!(core(&app).party_load(), load, "it asks first");
        press(&mut app, leave());
        assert_eq!(core(&app).party_load(), load - 10);
        press(&mut app, leave());
        assert_eq!(core(&app).party_load(), load - 10, "it asks each time");

        app.world_mut().write_message(HudAction::Pack);
        run(&mut app, 2);
        assert_eq!(open_page(&app), None);
    }

    /// The packs page puts a weapon in anyone's hand, in place of the one
    /// there, and takes it off again.
    #[test]
    fn the_packs_page_arms_the_player_and_a_companion() {
        let (mut world, _) = beside_syla(5);
        let player = world.player_id().unwrap();
        let donold = world.person_by_key("donold").unwrap();
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        sheet.carry(trade_book().good("war-spear").unwrap().item.clone());
        let mut app = trade_app(world, 360);
        app.world_mut().write_message(HudAction::Pack);
        run(&mut app, 3);
        let held = |app: &App, id: PersonId| {
            let sheet = core(app).people[id.index()].sheet.as_ref().unwrap();
            let item = sheet.in_slot(EquipSlot::MainHand);
            item.map(|item| item.name.clone()).unwrap_or_default()
        };
        assert_eq!(held(&app, player), "Trail Staff");
        let hold = |item: &str| TradeButton::Wear(item.into(), EquipSlot::MainHand);
        press(&mut app, hold("War Spear"));
        assert_eq!(held(&app, player), "War Spear");
        press(&mut app, TradeButton::Wearer(donold));
        press(&mut app, hold("Trail Staff"));
        assert_eq!(held(&app, donold), "Trail Staff");
        press(&mut app, TradeButton::TakeOff(EquipSlot::MainHand));
        assert_eq!(held(&app, donold), "");
        assert_eq!(held(&app, player), "War Spear");
        let pack = core(&app).party_pack();
        for name in ["Trail Staff", "Sword"] {
            assert!(pack.iter().any(|line| line.name == name), "{name}");
        }
    }

    /// The clock waits while the screen is open, and ending the talk closes
    /// a stall.
    #[test]
    fn time_stands_still_and_a_stall_closes_with_the_talk() {
        let (mut world, syla) = beside_syla(5);
        let mode = TimeMode::RealTime;
        world.apply(Command::SetTimeMode { mode }).unwrap();
        let mut app = trade_app(world, 800);
        ask_for_wares(&mut app, syla);
        let now = |app: &App| (core(app).absolute_minute(), core(app).second);
        let before = now(&app);
        run(&mut app, 30);
        assert_eq!(now(&app), before);
        app.world_mut().resource_mut::<GameWorld>().0.conversation = None;
        run(&mut app, 2);
        assert_eq!(open_page(&app), None);
        run(&mut app, 30);
        assert!(now(&app) > before);
    }
}
