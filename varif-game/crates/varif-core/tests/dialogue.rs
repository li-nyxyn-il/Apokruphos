//! Dialogue conditions and trees: what they read from the world, and how
//! conversations run through the commands.

use varif_core::{
    default_tree, load_world, time_on_foot, Action, Akstada, Band, Bucket, Choice, Command,
    CommandError, Compare, Condition, DialogueLine, DialogueTree, Entry, Event, FactionId,
    GameMinutes, Item, ItemType, Node, PersonId, Rarity, World, DEFAULT_START,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn person(world: &World, key: &str) -> PersonId {
    let index = world
        .people
        .iter()
        .position(|p| p.key == key)
        .expect("the person should exist");
    PersonId(index as u32)
}

fn walk(world: &mut World, stop: &str) {
    let to = world.find_place(stop).unwrap();
    while world.party_at != to || world.journey.is_some() {
        let left = world
            .journey
            .map(|journey| journey.left())
            .unwrap_or_else(|| world.road_between(world.party_at, to).unwrap().length);
        world
            .apply(Command::Travel {
                to,
                time: time_on_foot(left).min(GameMinutes::from_hours(8)),
            })
            .unwrap();
    }
}

/// The party at Yhlgrym's gate, where Hest stands.
fn at_yhlgrym(world: &mut World) {
    walk(world, "falls");
    walk(world, "yhlgrym");
}

fn set_attitude(world: &mut World, who: PersonId, index: u32) {
    world
        .apply(Command::SetAttitude { person: who, index })
        .unwrap();
}

#[test]
fn compare_between_is_inclusive() {
    let between = Compare::Between(30, 70);
    assert!(between.holds(30));
    assert!(between.holds(70));
    assert!(!between.holds(29));
    assert!(!between.holds(71));
    assert!(Compare::AtLeast(5).holds(5));
    assert!(Compare::AtMost(5).holds(5));
    assert!(!Compare::AtMost(5).holds(6));
}

/// The conditions that read the NPC and the factions: attitude, the primary
/// faction's hostility, friendliness and its band, and a faction's hostility
/// toward another from the table.
#[test]
fn conditions_read_the_npc_and_the_factions() {
    let mut world = first_leg();
    let hest = person(&world, "hest");
    assert!(Condition::Hostility(Compare::AtMost(50)).holds(&world, hest));
    assert!(!Condition::Hostility(Compare::AtMost(49)).holds(&world, hest));

    set_attitude(&mut world, hest, 60);
    assert!(Condition::Attitude(Compare::AtLeast(60)).holds(&world, hest));
    assert!(!Condition::Attitude(Compare::AtLeast(61)).holds(&world, hest));

    set_attitude(&mut world, hest, 50);
    assert!(Condition::Friendliness(Compare::Between(50, 50)).holds(&world, hest));
    assert!(Condition::Bucket(Bucket::Friendliness(Band::Average)).holds(&world, hest));
    assert!(!Condition::Bucket(Bucket::Friendliness(Band::High)).holds(&world, hest));

    let faction = |cmp| Condition::FactionHostility {
        from: FactionId::ECUMENCI,
        toward: FactionId::PLAYER,
        cmp,
    };
    assert!(faction(Compare::Between(50, 50)).holds(&world, hest));
    world
        .apply(Command::SetHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            index: 20,
        })
        .unwrap();
    assert!(faction(Compare::AtMost(20)).holds(&world, hest));
    assert!(!faction(Compare::AtLeast(21)).holds(&world, hest));
}

/// The conditions that read the rest of the world: nesting with All, Any and
/// Not, items the player or the NPC carries, flags, an hour span that may
/// wrap past midnight, follower, party and recruitable marks, and the site
/// the party stands at.
#[test]
fn conditions_read_the_world() {
    let mut world = first_leg();
    let hest = person(&world, "hest");

    let cond = Condition::All(vec![
        Condition::Always,
        Condition::Not(Box::new(Condition::Flag("x".into()))),
    ]);
    assert!(cond.holds(&world, hest));
    world.flags.insert("x".into());
    assert!(!cond.holds(&world, hest));
    assert!(!Condition::Any(vec![]).holds(&world, hest));
    assert!(Condition::All(vec![]).holds(&world, hest));

    let has = |count| Condition::PlayerHas {
        item: "Hearth Stone".into(),
        count,
    };
    assert!(has(1).holds(&world, hest));
    assert!(!has(2).holds(&world, hest));
    let npc_has = |item: &str, count| Condition::NpcHas {
        item: item.into(),
        count,
    };
    assert!(!npc_has("Hearth Stone", 1).holds(&world, hest));
    give_hest(&mut world, goods("Seal", 2));
    assert!(npc_has("Seal", 2).holds(&world, hest));
    assert!(!npc_has("Seal", 3).holds(&world, hest));
    assert!(!Condition::Flag("seen".into()).holds(&world, hest));
    world.flags.insert("seen".into());
    assert!(Condition::Flag("seen".into()).holds(&world, hest));

    let night = Condition::HourBetween { from: 22, to: 3 };
    let day = Condition::HourBetween { from: 9, to: 17 };
    let hour = world.hour;
    for (hour, is_night, is_day) in [
        (23, true, false),
        (1, true, false),
        (12, false, true),
        (9, false, true),
        (17, false, true),
        (18, false, false),
    ] {
        world.hour = hour;
        assert_eq!(night.holds(&world, hest), is_night, "night at {hour}");
        assert_eq!(day.holds(&world, hest), is_day, "day at {hour}");
    }
    world.hour = hour;

    let donold = person(&world, "donold");
    let jhonnohj = person(&world, "jhonnohj");
    assert!(Condition::IsFollower.holds(&world, donold));
    assert!(Condition::InParty.holds(&world, donold));
    assert!(Condition::Recruitable.holds(&world, jhonnohj));
    assert!(!Condition::IsFollower.holds(&world, jhonnohj));
    assert!(!Condition::InParty.holds(&world, jhonnohj));

    at_yhlgrym(&mut world);
    assert!(Condition::PartyAtSite("west-gate".into()).holds(&world, hest));
    assert!(!Condition::PartyAtSite("market".into()).holds(&world, hest));
}

fn goods(name: &str, count: u32) -> Item {
    Item {
        name: name.into(),
        item_type: ItemType::Goods,
        weight: 1,
        value: 1,
        count,
        durability: 1,
        rarity: Rarity::Basic,
        slot: None,
        effects: vec![],
        story: false,
    }
}

fn give_hest(world: &mut World, item: Item) {
    let hest = person(world, "hest");
    world.people[hest.index()]
        .sheet
        .as_mut()
        .unwrap()
        .carry(item);
}

fn count_of(world: &World, who: PersonId, name: &str) -> u32 {
    world.people[who.index()]
        .sheet
        .as_ref()
        .unwrap()
        .inventory
        .iter()
        .filter(|item| item.name == name)
        .map(|item| item.count)
        .sum()
}

fn player_id(world: &World) -> PersonId {
    PersonId(world.people.iter().position(|p| p.is_player()).unwrap() as u32)
}

fn node(key: &str, line: &str, choices: Vec<Choice>) -> Node {
    Node {
        key: key.into(),
        line: line.into(),
        sprite: None,
        choices,
        hub: false,
        by: None,
    }
}

fn choice(text: &str, actions: Vec<Action>, next: Option<&str>) -> Choice {
    Choice {
        text: text.into(),
        when: Condition::Always,
        actions,
        next: next.map(String::from),
    }
}

/// A world at Yhlgrym's gate with `tree` on Hest.
fn with_tree(tree: DialogueTree) -> (World, PersonId) {
    let mut world = first_leg();
    at_yhlgrym(&mut world);
    let hest = person(&world, "hest");
    world.people[hest.index()].tree = Some(tree);
    (world, hest)
}

fn entry(when: Condition, node: &str) -> Entry {
    Entry {
        when,
        node: node.into(),
    }
}

/// A tree with one node, "start", whose one choice runs `actions` and leads to `next`.
fn one_choice(actions: Vec<Action>, next: Option<&str>) -> DialogueTree {
    let mut nodes = vec![node(
        "start",
        "start line",
        vec![choice("go", actions, next)],
    )];
    if next == Some("after") {
        nodes.push(node("after", "after line", vec![]));
    }
    DialogueTree {
        entries: vec![entry(Condition::Always, "start")],
        nodes,
    }
}

fn opening(events: &[Event]) -> &str {
    match &events[0] {
        Event::ConversationOpened { opening, .. } => opening,
        other => panic!("expected ConversationOpened, got {other:?}"),
    }
}

#[test]
fn entry_chosen_by_hostility() {
    let tree = DialogueTree {
        entries: vec![
            entry(Condition::Hostility(Compare::AtMost(30)), "cold"),
            entry(Condition::Always, "warm"),
        ],
        nodes: vec![
            node("cold", "cold line", vec![]),
            node("warm", "warm line", vec![]),
        ],
    };
    let (mut world, hest) = with_tree(tree);
    let events = world.apply(Command::Interact { person: hest }).unwrap();
    assert_eq!(opening(&events), "warm line");
    world.apply(Command::EndConversation).unwrap();
    world
        .apply(Command::SetHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            index: 20,
        })
        .unwrap();
    let events = world.apply(Command::Interact { person: hest }).unwrap();
    assert_eq!(opening(&events), "cold line");
    assert_eq!(world.npc_line().as_deref(), Some("cold line"));
}

#[test]
fn no_entry_holds_means_nothing_to_say() {
    let tree = DialogueTree {
        entries: vec![entry(Condition::Flag("never".into()), "a")],
        nodes: vec![node("a", "line", vec![])],
    };
    let (mut world, hest) = with_tree(tree);
    assert_eq!(
        world.apply(Command::Interact { person: hest }),
        Err(CommandError::NothingToSay)
    );
    assert_eq!(world.conversation, None);
    assert_eq!(world.conversation_node, None);
}

#[test]
fn choice_conditions_filter_options() {
    let mut gated = choice("gated", vec![], None);
    gated.when = Condition::Attitude(Compare::AtLeast(90));
    let tree = DialogueTree {
        entries: vec![entry(Condition::Always, "a")],
        nodes: vec![node("a", "hi", vec![choice("open", vec![], None), gated])],
    };
    let (mut world, hest) = with_tree(tree);
    world.apply(Command::Interact { person: hest }).unwrap();
    let options = world.dialogue_options(hest);
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].text, "open");
    assert_eq!(options[0].label, "");
    world.apply(Command::EndConversation).unwrap();
    set_attitude(&mut world, hest, 95);
    world.apply(Command::Interact { person: hest }).unwrap();
    assert_eq!(world.dialogue_options(hest).len(), 2);
}

/// Say follows the choice's next node and replies with its line, or ends the
/// conversation when there is none.
#[test]
fn say_follows_next_and_replies_with_its_line() {
    let (mut world, hest) = with_tree(one_choice(vec![], Some("after")));
    world.apply(Command::Interact { person: hest }).unwrap();
    assert_eq!(world.npc_line().as_deref(), Some("start line"));
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    assert!(matches!(
        &events[..],
        [Event::Said { text, reply, .. }] if text == "go" && reply == "after line"
    ));
    assert_eq!(world.npc_line().as_deref(), Some("after line"));
    assert_eq!(world.conversation, Some(hest));
    assert_eq!(world.conversation_node.as_deref(), Some("after"));

    // A choice whose next is none ends the conversation.
    let (mut world, hest) = with_tree(one_choice(vec![], None));
    world.apply(Command::Interact { person: hest }).unwrap();
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    assert!(matches!(
        &events[..],
        [Event::Said { reply, .. }, Event::ConversationEnded { .. }] if reply.is_empty()
    ));
    assert_eq!(world.conversation, None);
    assert_eq!(world.conversation_node, None);
}

/// Changing attitude clamps to 0 to 100; changing hostility moves the
/// faction index.
#[test]
fn change_attitude_clamps_and_change_hostility_moves_the_index() {
    let (mut world, hest) = with_tree(one_choice(vec![Action::ChangeAttitude(200)], None));
    let attitude = world.standing(hest).unwrap().attitude;
    world.apply(Command::Interact { person: hest }).unwrap();
    world.apply(Command::Say { line: 0 }).unwrap();
    assert_eq!(world.standing(hest).unwrap().attitude, 100);

    world.people[hest.index()].tree = Some(one_choice(vec![Action::ChangeAttitude(-200)], None));
    world.apply(Command::Interact { person: hest }).unwrap();
    world.apply(Command::Say { line: 0 }).unwrap();
    assert_eq!(world.standing(hest).unwrap().attitude, 0);

    // Changing hostility moves the faction index. (Back at the starting
    // attitude first, as at 0 Hest will not talk.)
    set_attitude(&mut world, hest, attitude);
    world.people[hest.index()].tree = Some(one_choice(
        vec![Action::ChangeHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            by: -30,
        }],
        None,
    ));
    world.apply(Command::Interact { person: hest }).unwrap();
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::HostilityChanged { index: 20, .. })));
    assert_eq!(
        world.hostility_toward(&FactionId::ECUMENCI, &FactionId::PLAYER),
        20
    );
}

/// Give and take move stacks of goods, and of supplies by name.
#[test]
fn give_and_take_items_move_stacks() {
    let actions = vec![
        Action::GiveItem {
            item: "Seal".into(),
            count: 1,
        },
        Action::TakeItem {
            item: "Hearth Stone".into(),
            count: 1,
        },
    ];
    let (mut world, hest) = with_tree(one_choice(actions, None));
    give_hest(&mut world, goods("Seal", 2));
    let player = player_id(&world);
    world.apply(Command::Interact { person: hest }).unwrap();
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    assert_eq!(count_of(&world, hest, "Seal"), 1);
    assert_eq!(count_of(&world, player, "Seal"), 1);
    assert_eq!(count_of(&world, hest, "Hearth Stone"), 1);
    assert_eq!(count_of(&world, player, "Hearth Stone"), 0);
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ItemGiven { item, count: 1, .. } if item == "Seal"
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ItemTaken { item, count: 1, .. } if item == "Hearth Stone"
    )));

    // Supplies move by name too.
    let actions = vec![Action::TakeItem {
        item: "Food".into(),
        count: 2,
    }];
    world.people[hest.index()].tree = Some(one_choice(actions, None));
    let before = count_of(&world, player, "Food");
    assert!(before >= 2);
    world.apply(Command::Interact { person: hest }).unwrap();
    world.apply(Command::Say { line: 0 }).unwrap();
    assert_eq!(count_of(&world, player, "Food"), before - 2);
    assert_eq!(count_of(&world, hest, "Food"), 2);
}

/// Paying takes any coins in the party's packs and gives change, and a
/// choice whose whole price the party cannot meet is not offered.
#[test]
fn paying_takes_coins_and_hides_what_the_party_cannot_afford() {
    let pay = |copper| Action::Pay { copper };
    let (mut world, hest) = with_tree(one_choice(vec![pay(2)], None));
    let player = player_id(&world);
    for person in &mut world.people {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet
                .inventory
                .retain(|item| !ItemType::COINS.contains(&item.item_type));
        }
    }
    let can_pay = |world: &World, copper| Condition::CanPay { copper }.holds(world, hest);
    world.apply(Command::Interact { person: hest }).unwrap();
    assert!(world.dialogue_options(hest).is_empty());
    assert!(can_pay(&world, 0) && !can_pay(&world, 1));

    // One silver, worth 20 copper.
    world.people[player.index()]
        .sheet
        .as_mut()
        .unwrap()
        .carry(Item::supply(ItemType::Silver, 1));
    assert!(can_pay(&world, 20) && !can_pay(&world, 21));
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    assert!(events.contains(&Event::CoinsPaid {
        person: hest,
        copper: 2
    }));
    assert_eq!(world.party_purse(), 18);

    // Two payments in one answer are judged together.
    for (second, offered) in [(8, 1), (9, 0)] {
        world.people[hest.index()].tree = Some(one_choice(vec![pay(10), pay(second)], None));
        assert_eq!(world.dialogue_options(hest).len(), offered);
    }
}

#[test]
fn only_tonights_four_akstada_are_up() {
    let (world, hest) = with_tree(one_choice(vec![], None));
    let up: Vec<Akstada> = Akstada::ALL
        .into_iter()
        .filter(|sign| Condition::AkstadaUp(*sign).holds(&world, hest))
        .collect();
    assert_eq!(up.len(), 4);
    assert!(up.iter().all(|sign| world.sky.majors().contains(sign)));
}

#[test]
fn unpayable_give_hides_the_choice() {
    let actions = vec![Action::GiveItem {
        item: "Seal".into(),
        count: 5,
    }];
    let (mut world, hest) = with_tree(one_choice(actions, None));
    give_hest(&mut world, goods("Seal", 2));
    world.apply(Command::Interact { person: hest }).unwrap();
    assert!(world.dialogue_options(hest).is_empty());
    assert_eq!(
        world.apply(Command::Say { line: 0 }),
        Err(CommandError::UnknownLine(0))
    );
}

#[test]
fn actions_are_all_or_nothing() {
    let actions = vec![
        Action::SetFlag("a".into()),
        Action::ChangeHostility {
            from: FactionId::PLAYER,
            toward: FactionId::PLAYER,
            by: -10,
        },
    ];
    let (mut world, hest) = with_tree(one_choice(actions, Some("after")));
    world.apply(Command::Interact { person: hest }).unwrap();
    let result = world.apply(Command::Say { line: 0 });
    assert!(
        matches!(result, Err(CommandError::ActionFailed(_))),
        "{result:?}"
    );
    assert!(!world.flags.contains("a"));
    assert_eq!(world.conversation_node.as_deref(), Some("start"));
}

#[test]
fn recruit_and_start_combat() {
    let (mut world, hest) = with_tree(one_choice(vec![Action::Recruit], None));
    world.apply(Command::Interact { person: hest }).unwrap();
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::Recruited { .. })));
    let person = &world.people[hest.index()];
    assert!(person.in_party);
    assert!(person.is_follower());
    assert!(person
        .sheet
        .as_ref()
        .unwrap()
        .belongs_to(&FactionId::PLAYER));

    let (mut world, hest) = with_tree(one_choice(vec![Action::StartCombat], Some("after")));
    world.apply(Command::Interact { person: hest }).unwrap();
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    let kinds: Vec<_> = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::CombatStarted { .. } | Event::ConversationEnded { .. }
            )
        })
        .collect();
    assert!(matches!(
        kinds[..],
        [Event::CombatStarted { .. }, Event::ConversationEnded { .. }]
    ));
    assert_eq!(world.conversation, None);
    assert_eq!(world.conversation_node, None);
    // The fight opens once the conversation has closed.
    assert!(events.iter().any(|e| matches!(e, Event::FightBegan { .. })));
    assert!(world.fight.is_some());
}

#[test]
fn grant_and_journal_and_flags() {
    let actions = vec![
        Action::GrantItem(goods("Token", 3)),
        Action::WriteJournal("Met Hest.".into()),
        Action::SetFlag("met".into()),
        Action::SetFlag("temp".into()),
        Action::ClearFlag("temp".into()),
        Action::SetRecruitable(true),
    ];
    let (mut world, hest) = with_tree(one_choice(actions, None));
    let player = player_id(&world);
    world.apply(Command::Interact { person: hest }).unwrap();
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    assert_eq!(count_of(&world, player, "Token"), 3);
    assert!(world.journal.iter().any(|entry| entry.text == "Met Hest."));
    assert!(world.flags.contains("met"));
    assert!(!world.flags.contains("temp"));
    assert!(world.people[hest.index()].recruitable);
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ItemGranted { item, count: 3 } if item == "Token"
    )));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::FlagSet { flag } if flag == "met")));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::FlagCleared { flag } if flag == "temp")));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::JournalWritten { .. })));
    assert!(events.iter().any(|e| matches!(
        e,
        Event::RecruitableChanged {
            recruitable: true,
            ..
        }
    )));
}

/// An NPC without a tree opens the default start node; a line with a reply
/// moves to it and offers the lines again; and an old save mid-conversation
/// without a node reads as the start.
#[test]
fn npc_without_a_tree_opens_the_default_start_node() {
    let mut world = first_leg();
    at_yhlgrym(&mut world);
    let syla = person(&world, "syla");
    let site = world.people[syla.index()].site.expect("at a site");
    world.apply(Command::Walk { to: site }).unwrap();
    let events = world.apply(Command::Interact { person: syla }).unwrap();
    assert_eq!(opening(&events), "");
    assert_eq!(world.conversation_node.as_deref(), Some(DEFAULT_START));
    assert_eq!(world.npc_line(), None);
    let before = world.dialogue_options(syla);
    assert!(!before.is_empty());
    assert!(before.iter().any(|o| o.label == "average friendliness"));

    let tree = world.tree_of(syla).unwrap();
    let start = tree.node(DEFAULT_START).unwrap();
    let index = before
        .iter()
        .position(|option| {
            start
                .choices
                .iter()
                .any(|c| c.text == option.text && c.next.as_deref() != Some(DEFAULT_START))
        })
        .expect("a line with a reply");
    let events = world.apply(Command::Say { line: index }).unwrap();
    let reply = events
        .iter()
        .find_map(|event| match event {
            Event::Said { reply, .. } => Some(reply.clone()),
            _ => None,
        })
        .unwrap();
    assert!(!reply.is_empty());
    assert_eq!(world.npc_line(), Some(reply));
    assert_eq!(world.conversation, Some(syla), "still talking");
    assert_eq!(world.dialogue_options(syla), before);

    world.conversation_node = None;
    assert_eq!(world.dialogue_options(syla), before);
    world.apply(Command::Say { line: 0 }).unwrap();
}

#[test]
fn default_tree_makes_a_start_node_and_a_node_per_reply() {
    let lines = vec![
        DialogueLine {
            bucket: Bucket::Follower,
            text: "Hello".into(),
            reply: "Hi".into(),
        },
        DialogueLine {
            bucket: Bucket::Attitude(Band::Low),
            text: "Hm".into(),
            reply: String::new(),
        },
    ];
    let tree = default_tree(&lines);
    assert_eq!(tree.entries.len(), 1);
    assert_eq!(tree.entries[0].when, Condition::Always);
    assert_eq!(tree.entries[0].node, DEFAULT_START);
    let keys: Vec<&str> = tree.nodes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, [DEFAULT_START, "reply-1"]);
    let start = tree.node(DEFAULT_START).unwrap();
    assert_eq!(start.line, "");
    assert_eq!(start.choices[0].when, Condition::Bucket(Bucket::Follower));
    assert_eq!(start.choices[0].next.as_deref(), Some("reply-1"));
    assert_eq!(start.choices[1].next.as_deref(), Some(DEFAULT_START));
    assert_eq!(tree.node("reply-1").unwrap().line, "Hi");
    assert_eq!(tree.node("reply-1").unwrap().choices, start.choices);
    assert_eq!(varif_core::check_tree(&tree, &[], &[], &[]), Ok(()));
}

#[test]
fn two_gives_summing_past_the_pack_hide_the_choice() {
    let give = || Action::GiveItem {
        item: "Seal".into(),
        count: 1,
    };
    let (mut world, hest) = with_tree(one_choice(vec![give(), give()], None));
    give_hest(&mut world, goods("Seal", 1));
    world.apply(Command::Interact { person: hest }).unwrap();
    assert!(world.dialogue_options(hest).is_empty());
    give_hest(&mut world, goods("Seal", 1));
    assert_eq!(world.dialogue_options(hest).len(), 1);
}

#[test]
fn zero_count_gives_emit_nothing() {
    let actions = vec![Action::GiveItem {
        item: "Seal".into(),
        count: 0,
    }];
    let (mut world, hest) = with_tree(one_choice(actions, None));
    world.apply(Command::Interact { person: hest }).unwrap();
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    assert!(!events.iter().any(|e| matches!(e, Event::ItemGiven { .. })));
}

#[test]
fn dangling_nodes_are_missing_node_errors() {
    let tree = DialogueTree {
        entries: vec![entry(Condition::Always, "ghost")],
        nodes: vec![],
    };
    let (mut world, hest) = with_tree(tree);
    assert_eq!(
        world.apply(Command::Interact { person: hest }),
        Err(CommandError::MissingNode("ghost".into()))
    );
    assert_eq!(world.conversation, None);

    let (mut world, hest) = with_tree(one_choice(vec![], Some("ghost")));
    world.apply(Command::Interact { person: hest }).unwrap();
    assert_eq!(
        world.apply(Command::Say { line: 0 }),
        Err(CommandError::MissingNode("ghost".into()))
    );
    assert_eq!(world.conversation_node.as_deref(), Some("start"));
}

#[test]
fn tree_npc_too_hostile_still_will_not_talk() {
    let (mut world, hest) = with_tree(one_choice(vec![], None));
    world
        .apply(Command::SetHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            index: 0,
        })
        .unwrap();
    let events = world.apply(Command::Interact { person: hest }).unwrap();
    assert!(matches!(
        events[..],
        [Event::TooHostileToTalk { .. }, Event::FightBegan { .. }]
    ));
    assert_eq!(world.conversation, None);
}
