//! The player sheet: what a valid character is, and what the data file may say.

use varif_core::{
    load_world, Akstada, Blood, DataError, Heritage, Item, ItemType, Rarity, Role, SheetError,
    Tongue, World, BASE_FATIGUE, BASE_HEALTH, BASE_LEVEL, BASE_RESILIENCE, SUPPLY_DURABILITY,
    SUPPLY_VALUE, SUPPLY_WEIGHT,
};

const FIRST_LEG: &str = include_str!("../../../data/first_leg.ron");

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

#[test]
fn age_must_fall_between_sixteen_and_forty() {
    assert!(with_sheet("Player", 16, "Maphlian", "Farmer", "").is_ok());
    assert!(with_sheet("Player", 40, "Maphlian", "Farmer", "").is_ok());
    assert_eq!(
        bad_sheet(with_sheet("Player", 15, "Maphlian", "Farmer", "")),
        SheetError::AgeOutOfRange(15)
    );
    assert_eq!(
        bad_sheet(with_sheet("Player", 41, "Maphlian", "Farmer", "")),
        SheetError::AgeOutOfRange(41)
    );
    // An NPC is not held to the player's age.
    assert!(with_sheet("Npc(follower: false)", 8, "Maphlian", "Farmer", "").is_ok());
    assert!(with_sheet("Npc(follower: false)", 80, "Maphlian", "Farmer", "").is_ok());
}

#[test]
fn a_sheet_needs_a_tongue_and_a_background() {
    assert_eq!(
        bad_sheet(with_sheet("Player", 20, "", "Farmer", "")),
        SheetError::NoTongue
    );
    assert_eq!(
        bad_sheet(with_sheet("Player", 20, "Maphlian, Maphlian", "Farmer", "")),
        SheetError::DuplicateTongue(Tongue::Maphlian)
    );
    assert_eq!(
        bad_sheet(with_sheet("Player", 20, "Maphlian", "   ", "")),
        SheetError::BlankBackground
    );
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
fn a_bad_inventory_is_reported() {
    assert_eq!(
        bad_sheet(with_sheet(
            "Player",
            20,
            "Shentz",
            "Farmer",
            r#"inventory: [(name: "Knife", type: Goods, count: 0)]"#,
        )),
        SheetError::EmptyStack("Knife".to_string())
    );
    assert_eq!(
        bad_sheet(with_sheet(
            "Player",
            20,
            "Shentz",
            "Farmer",
            r#"inventory: [(name: "  ", type: Goods, count: 1)]"#,
        )),
        SheetError::BlankItem
    );
    assert_eq!(
        bad_sheet(with_sheet(
            "Player",
            20,
            "Shentz",
            "Farmer",
            r#"inventory: [
                (name: "Knife", type: Goods, count: 1),
                (name: "Knife", type: Goods, count: 1),
            ]"#,
        )),
        SheetError::DuplicateItem("Knife".to_string())
    );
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
