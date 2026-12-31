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
    sheet.carry(trade_book().good("spear").unwrap().item.clone());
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
    press(&mut app, hold("Spear"));
    assert_eq!(held(&app, player), "Spear");
    press(&mut app, TradeButton::Wearer(donold));
    press(&mut app, hold("Trail Staff"));
    assert_eq!(held(&app, donold), "Trail Staff");
    press(&mut app, TradeButton::TakeOff(EquipSlot::MainHand));
    assert_eq!(held(&app, donold), "");
    assert_eq!(held(&app, player), "Spear");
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

/// In the middle of a fight the page changes what is in the hands. Coats and
/// what is to be left behind wait.
#[test]
fn in_a_fight_only_the_hands_can_be_changed() {
    use varif_core::combat::live::{Footing, Spot, Way};
    use varif_core::combat::Stands;
    use varif_core::{Equipped, WorldCell};
    struct Flat;
    impl Footing for Flat {
        fn at(&self, _: WorldCell) -> Option<(i16, u8)> {
            Some((0, 0))
        }
    }
    let (mut world, _) = beside_syla(5);
    world.conversation = None;
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    let sword = trade_book().good("sword").unwrap().item.clone();
    let coat = Item {
        name: "Coat".into(),
        slot: Some(EquipSlot::Body),
        effects: Vec::new(),
        ..sword.clone()
    };
    sheet.equipped = vec![Equipped {
        slot: EquipSlot::Body,
        item: coat.clone(),
    }];
    let fur = Item {
        name: "Fur Coat".into(),
        ..coat
    };
    sheet.inventory = vec![fur, sword];
    let own = |world: &VarifWorld| page(world, PackPage::Own, &Deal::default());
    let before = own(&world);
    assert!(row(&before.pack, "Fur Coat").slot.is_some());
    assert!(!before.notes.iter().any(|note| note == FIGHT_NOTE));

    let mob = varif_core::MobId::new("wolf");
    world.apply(Command::MeetMobs { mob, count: 1 }).unwrap();
    let stands = Stands {
        player: Spot::middle(WorldCell::new(0, 0)),
        facing: Way::EAST,
        people: BTreeMap::new(),
    };
    assert!(world.fight_here(&Flat, &stands));
    let fighting = own(&world);
    assert_eq!(row(&fighting.pack, "Sword").slot, Some(EquipSlot::MainHand));
    assert_eq!(fighting.pack[0].item, "Sword");
    assert_eq!(row(&fighting.pack, "Fur Coat").slot, None);
    assert!(fighting.pack.iter().all(|row| !row.leave));
    let worn = fighting.worn.unwrap();
    assert_eq!(row(&worn.rows, "Coat").slot, None);
    assert!(fighting.notes.iter().any(|note| note == FIGHT_NOTE));
}
