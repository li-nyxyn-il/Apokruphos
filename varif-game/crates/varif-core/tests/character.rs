//! The player sheet: what a valid character is, and what the data file may say.

use varif_core::{
    load_world, Akstada, Blood, DataError, Heritage, Item, ItemType, Rarity, Role, SheetError,
    Tongue, World, BASE_FATIGUE, BASE_HEALTH, BASE_LEVEL, BASE_RESILIENCE, SUPPLY_DURABILITY,
    SUPPLY_VALUE, SUPPLY_WEIGHT,
};

mod common;
use common::FIRST_LEG;

fn with_sheet(
    role: &str,
    age: u32,
    tongues: &str,
    background: &str,
    extra: &str,
) -> Result<World, DataError> {
    let text = format!(
        r#"(
            start: (year: 192, month: 1, day: 1, seed: 1, party_at: "a"),
            places: [(key: "a", name: "A", kind: Town)],
            people: [(
                key: "pylgrym",
                name: "The Pylgrym",
                title: "Pylgrym",
                at: "a",
                in_party: true,
                sheet: Some((
                    role: {role},
                    age: {age},
                    blood: Red,
                    heritage: Maphlian,
                    akstada: Hare,
                    tongues: [{tongues}],
                    background: "{background}",
                    {extra}
                )),
            )],
        )"#
    );
    load_world(&text)
}

fn bad_sheet(result: Result<World, DataError>) -> SheetError {
    match result.expect_err("the sheet should be refused") {
        DataError::BadSheet { person, error } => {
            assert_eq!(person, "The Pylgrym");
            error
        }
        other => panic!("expected a bad sheet, got {other}"),
    }
}

#[test]
fn the_pylgrym_starts_from_the_base() {
    let world = load_world(FIRST_LEG).expect("the first leg data should load");
    let player = world.player().expect("the party should have a player");
    assert_eq!(player.name, "The Pylgrym");

    let sheet = player.sheet.as_ref().unwrap();
    assert_eq!(sheet.role, Role::Player);
    assert_eq!(sheet.primary, varif_core::FactionId::PLAYER);
    assert!(sheet.secondary.is_empty());
    assert_eq!(sheet.faction_label(&world), "Player");
    assert_eq!(sheet.age, 20);
    assert_eq!(sheet.blood, Blood::Red);
    assert_eq!(sheet.heritage, Heritage::Shentzi);
    assert_eq!(sheet.akstada, Akstada::Pylgrym);
    assert_eq!(sheet.tongues, vec![Tongue::Shentz, Tongue::Maphlian]);
    assert_eq!(sheet.tongue_list(), "Shentz, Maphlian");
    assert_eq!(sheet.background, "Pylgrym");
    assert_eq!(sheet.health, BASE_HEALTH);
    assert_eq!(sheet.fatigue, BASE_FATIGUE);
    assert_eq!(sheet.resilience, BASE_RESILIENCE);
    assert_eq!(sheet.vitality(), 100);
    assert_eq!(sheet.willpower(), 100);
    assert_eq!(sheet.fortitude(), 100);
    assert_eq!(sheet.level, BASE_LEVEL);
    assert_eq!(sheet.holding(ItemType::Wood), 5);
    assert_eq!(sheet.holding(ItemType::Water), 5);
    assert_eq!(sheet.holding(ItemType::Food), 5);
    assert_eq!(sheet.holding(ItemType::Copper), 10);
    assert!(sheet
        .inventory
        .iter()
        .filter(|item| item.item_type.is_supply())
        .all(|item| {
            item.weight == SUPPLY_WEIGHT
                && item.value == SUPPLY_VALUE
                && item.durability == SUPPLY_DURABILITY
                && item.rarity == Rarity::Basic
        }));
    assert_eq!(sheet.holding_goods("knife"), 0);
}

#[test]
fn derived_stats_are_the_floor_of_the_square_root_of_the_product() {
    let mut world =
        with_sheet("Player", 20, "Maphlian", "Farmer", "").expect("the sheet should load");
    let sheet = world.people[0].sheet.as_mut().unwrap();

    // Health 100 and fatigue 100: 100 * 100 is a perfect square.
    assert_eq!(sheet.health, 100);
    assert_eq!(sheet.fatigue, 100);
    assert_eq!(sheet.vitality(), 100);

    // Fatigue 50 and resilience 110: 50 * 110 = 5500, and 74² = 5476.
    sheet.fatigue = 50;
    sheet.resilience = 110;
    assert_eq!(sheet.willpower(), 74);

    // Resilience 8 and health 15: 8 * 15 = 120, which is not a square.
    // 10² = 100 and 11² = 121, so the floor is 10.
    sheet.resilience = 8;
    sheet.health = 15;
    assert_eq!(sheet.fortitude(), 10);
}

/// A player's age must fall between sixteen and forty (an NPC is not held to
/// it); a sheet needs one each of its tongues and a background; and an
/// inventory may hold no empty stack, blank item name or item twice.
#[test]
fn a_sheet_out_of_the_rules_is_refused_with_its_reason() {
    for age in [16, 40] {
        assert!(
            with_sheet("Player", age, "Maphlian", "Farmer", "").is_ok(),
            "age {age}"
        );
    }
    for age in [8, 80] {
        assert!(
            with_sheet("Npc(follower: false)", age, "Maphlian", "Farmer", "").is_ok(),
            "an NPC of {age}"
        );
    }
    let knife = r#"(name: "Knife", type: Goods, count: 1)"#;
    for (case, age, tongues, background, inventory, error) in [
        (
            "too young",
            15,
            "Maphlian",
            "Farmer",
            String::new(),
            SheetError::AgeOutOfRange(15),
        ),
        (
            "too old",
            41,
            "Maphlian",
            "Farmer",
            String::new(),
            SheetError::AgeOutOfRange(41),
        ),
        (
            "no tongue",
            20,
            "",
            "Farmer",
            String::new(),
            SheetError::NoTongue,
        ),
        (
            "a tongue twice",
            20,
            "Maphlian, Maphlian",
            "Farmer",
            String::new(),
            SheetError::DuplicateTongue(Tongue::Maphlian),
        ),
        (
            "blank background",
            20,
            "Maphlian",
            "   ",
            String::new(),
            SheetError::BlankBackground,
        ),
        (
            "an empty stack",
            20,
            "Shentz",
            "Farmer",
            r#"(name: "Knife", type: Goods, count: 0)"#.to_string(),
            SheetError::EmptyStack("Knife".to_string()),
        ),
        (
            "a blank item",
            20,
            "Shentz",
            "Farmer",
            r#"(name: "  ", type: Goods, count: 1)"#.to_string(),
            SheetError::BlankItem,
        ),
        (
            "an item twice",
            20,
            "Shentz",
            "Farmer",
            format!("{knife}, {knife}"),
            SheetError::DuplicateItem("Knife".to_string()),
        ),
    ] {
        let extra = if inventory.is_empty() {
            String::new()
        } else {
            format!("inventory: [{inventory}]")
        };
        assert_eq!(
            bad_sheet(with_sheet("Player", age, tongues, background, &extra)),
            error,
            "{case}"
        );
    }
}

#[test]
fn the_inventory_stacks_by_type() {
    let mut world = with_sheet(
        "Player",
        20,
        "Aphlian",
        "Carter",
        r#"inventory: [(name: "Knife", type: Goods, weight: 1, value: 1, count: 1, durability: 1)]"#,
    )
    .expect("one knife is a valid inventory");
    let sheet = world.people[0].sheet.as_mut().unwrap();
    assert_eq!(sheet.holding_goods("Knife"), 1);

    sheet.carry(Item::goods("Knife", 2));
    sheet.carry(Item::goods("Rope", 1));
    sheet.carry(Item::goods("Rope", 0));
    sheet.carry(Item::supply(ItemType::Food, 2));
    sheet.carry(Item::supply(ItemType::Food, 3));
    assert_eq!(sheet.holding_goods("Knife"), 3);
    assert_eq!(sheet.holding_goods("Rope"), 1);
    assert_eq!(sheet.holding(ItemType::Food), 5);
    let food = sheet
        .inventory
        .iter()
        .find(|item| item.item_type == ItemType::Food)
        .unwrap();
    assert_eq!(
        (
            food.weight,
            food.value,
            food.count,
            food.durability,
            food.rarity
        ),
        (
            SUPPLY_WEIGHT,
            SUPPLY_VALUE,
            5,
            SUPPLY_DURABILITY,
            Rarity::Basic
        )
    );
    assert_eq!(sheet.inventory.len(), 3);

    let saved = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(saved, world);
}

#[test]
fn rarity_is_seven_levels_and_supplies_start_basic() {
    assert_eq!(
        Rarity::ALL.map(Rarity::name),
        [
            "Basic",
            "Common",
            "Notable",
            "Great",
            "Legendary",
            "Mythic",
            "Apocryphal",
        ]
    );
    assert!(Rarity::ALL.windows(2).all(|pair| pair[0] < pair[1]));

    for kind in [
        ItemType::Food,
        ItemType::Water,
        ItemType::Wood,
        ItemType::Copper,
    ] {
        let supply = Item::supply(kind, 1);
        assert_eq!(supply.rarity, Rarity::Basic);
        assert_eq!(supply.item_type, kind);
    }

    let inventory = Rarity::ALL
        .iter()
        .map(|rarity| {
            format!(
                r#"(name: "{}", type: Goods, count: 1, rarity: {:?})"#,
                rarity.name(),
                rarity
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let world = with_sheet(
        "Player",
        20,
        "Shentz",
        "Farmer",
        &format!("inventory: [{inventory}]"),
    )
    .expect("each rarity should load");
    let sheet = world.people[0].sheet.as_ref().unwrap();
    assert_eq!(sheet.inventory.len(), Rarity::ALL.len());
    for (item, rarity) in sheet.inventory.iter().zip(Rarity::ALL) {
        assert_eq!(item.name, rarity.name());
        assert_eq!(item.rarity, rarity);
    }
    let saved = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(saved.people[0].sheet, world.people[0].sheet);

    let omitted = with_sheet(
        "Player",
        20,
        "Shentz",
        "Farmer",
        r#"inventory: [(name: "Food", type: Food, count: 1)]"#,
    )
    .expect("a supply with no rarity starts at Basic");
    let food = &omitted.people[0].sheet.as_ref().unwrap().inventory[0];
    assert_eq!(food.item_type, ItemType::Food);
    assert_eq!(food.rarity, Rarity::Basic);

    let bad = with_sheet(
        "Player",
        20,
        "Shentz",
        "Farmer",
        r#"inventory: [(name: "Relic", type: Goods, count: 1, rarity: Unique)]"#,
    );
    match bad.expect_err("an unknown rarity should be refused") {
        DataError::Parse(message) => {
            assert!(
                message.contains("Unique") || message.contains("Rarity"),
                "the parse error should name the rarity, got {message}"
            );
        }
        other => panic!("expected a parse error, got {other}"),
    }
}

#[test]
fn a_person_with_no_sheet_still_loads() {
    let text = r#"(
        start: (year: 192, month: 1, day: 1, seed: 1, party_at: "a"),
        places: [(key: "a", name: "A", kind: Town)],
        people: [(key: "host", name: "The Host", title: "Innkeeper", at: "a")],
    )"#;
    let world = load_world(text).unwrap();
    assert!(world.player().is_none());
    assert!(world.people[0].sheet.is_none());
}

#[test]
fn an_npc_keeps_follower_status_and_a_faction() {
    let text = r#"(
        start: (year: 192, month: 1, day: 1, seed: 1, party_at: "a"),
        places: [(key: "a", name: "A", kind: Town)],
        people: [
            (
                key: "pylgrym",
                name: "The Pylgrym",
                title: "Pylgrym",
                at: "a",
                in_party: true,
                sheet: Some((
                    role: Player,
                    age: 20,
                    blood: Red,
                    heritage: Shentzi,
                    akstada: Pylgrym,
                    tongues: [Shentz],
                    background: "Pylgrym",
                )),
            ),
            (
                key: "guide",
                name: "The Guide",
                title: "Guide",
                at: "a",
                in_party: true,
                sheet: Some((
                    role: Npc(follower: true),
                    age: 54,
                    blood: Blue,
                    heritage: Aphlian,
                    akstada: Fox,
                    tongues: [Aphlian, Ecumene],
                    background: "Prelate",
                    primary: Ecumenci,
                )),
            ),
        ],
    )"#;
    let world = load_world(text).unwrap();
    assert_eq!(world.player().unwrap().key, "pylgrym");
    let followers: Vec<_> = world
        .followers()
        .map(|person| person.key.as_str())
        .collect();
    assert_eq!(followers, ["guide"]);
    let guide = world.followers().next().unwrap().sheet.as_ref().unwrap();
    assert_eq!(guide.role.attitude(), Some(varif_core::BASE_ATTITUDE));
    assert!(guide.role.is_follower());
    assert_eq!(guide.primary, varif_core::FactionId::ECUMENCI);
    assert_eq!(guide.secondary, vec![varif_core::FactionId::PLAYER]);
    assert_eq!(guide.faction_label(&world), "Ecumenci");
}

#[test]
fn two_players_are_refused() {
    let text = r#"(
        start: (year: 192, month: 1, day: 1, seed: 1, party_at: "a"),
        places: [(key: "a", name: "A", kind: Town)],
        people: [
            (
                key: "one",
                name: "One",
                title: "Pylgrym",
                at: "a",
                in_party: true,
                sheet: Some((
                    role: Player,
                    age: 20,
                    blood: Red,
                    heritage: Maphlian,
                    akstada: Hare,
                    tongues: [Maphlian],
                    background: "Pylgrym",
                )),
            ),
            (
                key: "two",
                name: "Two",
                title: "Pylgrym",
                at: "a",
                in_party: true,
                sheet: Some((
                    role: Player,
                    age: 21,
                    blood: Red,
                    heritage: Maphlian,
                    akstada: Hare,
                    tongues: [Maphlian],
                    background: "Pylgrym",
                )),
            ),
        ],
    )"#;
    assert_eq!(load_world(text).unwrap_err(), DataError::TwoPlayers);
}

#[test]
fn the_choices_a_new_character_is_offered() {
    assert_eq!(Blood::ALL.len(), 3);
    assert_eq!(Heritage::ALL.len(), 9);
    assert_eq!(Akstada::ALL.len(), 21);
    assert_eq!(Tongue::ALL.len(), 10);
    for blood in Blood::ALL {
        assert!(!blood.name().is_empty());
    }
    for sign in Akstada::ALL {
        assert!(sign.name().starts_with("the "));
    }
}
