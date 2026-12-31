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
use varif_core::text::person_name;
use varif_core::trade::{regard_words, DEAL_MINUTES};
use varif_core::{
    arms, trade_book, Command, EquipSlot, Event, Offer, PersonId, TradeView, World as VarifWorld,
    OX,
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
/// What the packs page says in the middle of a fight.
const FIGHT_NOTE: &str =
    "The fight waits while you look. You can change what is in your hands, and nothing else.";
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
    // In the middle of a fight there is only time for what is in the hands.
    let fighting = world.fight_goes_on_live();
    let own = || -> Vec<Row> {
        let animals = world.party_mounts().chain(world.party_animals(OX));
        let animals = animals.map(|animal| Row {
            name: animal.name.clone(),
            note: match animal.mob.as_str() {
                OX => "an ox, walks with you".to_string(),
                _ => format!("a {}, walks with you", animal.mob.name().to_lowercase()),
            },
            item: animal.name.clone(),
            leave: !fighting,
            ..Row::default()
        });
        let mut pack = world.party_pack();
        if fighting {
            // What can be taken in hand comes first.
            pack.sort_by_key(|line| !line.slot.is_some_and(|slot| may_change(world, slot)));
        }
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
                leave: !line.story && !fighting,
                // Nothing changes hands at a stall but goods.
                slot: line
                    .slot
                    .filter(|slot| open == PackPage::Own && may_change(world, *slot)),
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
                .chain(fighting.then(|| FIGHT_NOTE.to_string()))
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
                    .and_then(|good| good.item.weapon_words()),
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

/// Whether what is worn there can be changed now.
fn may_change(world: &VarifWorld, slot: EquipSlot) -> bool {
    !world.fight_goes_on_live() || arms::HANDS.contains(&slot)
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
                note: with_weapon(slot.name().to_string(), item.weapon_words()),
                slot: Some(slot).filter(|slot| may_change(world, *slot)),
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

fn with_weapon(note: String, weapon: Option<String>) -> String {
    match weapon {
        Some(weapon) => format!("{note}. {weapon}"),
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
            Some(TradeButton::Wear(item, slot)) if game.0.fight_goes_on_live() => {
                let who = worn(&game.0, next.wearer).map(|worn| worn.who);
                let change = game.0.take_in_hand(&item, slot, who);
                commands.write_batch(change.into_iter().map(GameCommand));
            }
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
pub(crate) mod tests;
