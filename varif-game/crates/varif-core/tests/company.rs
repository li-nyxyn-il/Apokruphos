//! The company, and the few who go with the player (plan track T3).

mod common;
use common::FIRST_LEG;
use varif_core::combat::{Fate, Side, Standing};
use varif_core::{
    load_world, CaptiveOption, CaptorKind, Command, CommandError, DebugCommand, Event, GameMinutes,
    MobId, PersonId, SiteKind, World, GO_WITH,
};

/// The first leg, with as many followers like Donold as make `others`, in
/// Sthepenhall. Nobody has been told to stay or to go.
fn followed_by(others: usize) -> (World, Vec<PersonId>) {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    let donold = world.person_by_key("donold").unwrap();
    assert!(world.person(donold).unwrap().in_party);
    let mut company = vec![donold];
    while company.len() < others {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend{}", company.len());
        friend.name = format!("Friend {}", company.len());
        company.push(PersonId(world.people.len() as u32));
        world.people.push(friend);
    }
    let away = |world: &World| world.party_ids().len() - 1;
    // Anyone else who follows from the start makes the count wrong.
    assert_eq!(away(&world), others);
    (world, company)
}

fn on_the_road(world: &mut World) {
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::new(120);
    world.apply(Command::Travel { to, time }).unwrap();
}

/// Puts the party at the first site of this kind in the place it is in.
fn stand_at(world: &mut World, kind: SiteKind) {
    let place = world.place(world.party_at).unwrap();
    let at = place.sites.iter().position(|site| site.kind == kind);
    let site = varif_core::SiteId(at.expect("the town has one") as u32);
    let place = world.party_at;
    let go = DebugCommand::Teleport {
        place,
        site: Some(site),
    };
    world.apply(Command::Debug(go)).unwrap();
}

fn go_with(world: &mut World, people: &[PersonId]) -> Result<Vec<Event>, CommandError> {
    let people = people.to_vec();
    world.apply(Command::GoWith { people })
}

/// The people on the party's side of the fight that is on.
fn field(world: &World) -> Vec<PersonId> {
    let active = world.fight.as_ref().expect("a fight is on");
    let fighters = active.fight.fighters.values();
    let mut ours: Vec<_> = fighters
        .filter(|f| f.side == Side::PARTY)
        .filter_map(|f| active.person_of(f.key))
        .collect();
    ours.sort();
    ours
}

/// Meets two wolves, and gives back who took the field.
fn fight(world: &mut World) -> Vec<PersonId> {
    let mob = MobId::new("wolf");
    world.apply(Command::MeetMobs { mob, count: 2 }).unwrap();
    field(world)
}

/// The foes all fall, and are left where they lie.
fn win(world: &mut World) {
    let fight = &mut world.fight.as_mut().unwrap().fight;
    for foe in fight
        .fighters
        .values_mut()
        .filter(|f| f.side != Side::PARTY)
    {
        foe.standing = Standing::Downed;
        foe.health = 0;
    }
    let plans = Default::default();
    world.apply(Command::SubmitPlans { plans }).unwrap();
    while let Some(active) = &world.fight {
        let fighter = *active.fates_due.first().expect("the fight is decided");
        let fate = Fate::Leave;
        world.apply(Command::ChooseFate { fighter, fate }).unwrap();
    }
}

#[test]
fn a_small_party_all_goes_as_before() {
    let (mut world, company) = followed_by(3);
    let all = world.party_ids();
    assert_eq!(world.going(), all);
    assert_eq!(world.company_here(), all);
    on_the_road(&mut world);
    let mut everyone = company.clone();
    everyone.push(world.player_id().unwrap());
    everyone.sort();
    assert_eq!(fight(&mut world), everyone);
}

#[test]
fn six_is_the_most_on_the_field() {
    let (mut world, company) = followed_by(20);
    on_the_road(&mut world);
    let numbers = world.company();
    assert_eq!(
        (numbers.people, numbers.going, numbers.fighting),
        (21, 6, 6)
    );
    let chosen = &company[10..15];
    go_with(&mut world, chosen).unwrap();
    let ours = fight(&mut world);
    assert_eq!(ours.len(), GO_WITH + 1);
    assert!(chosen.iter().all(|id| ours.contains(id)));
}

#[test]
fn only_followers_can_be_chosen_and_only_five() {
    let (mut world, company) = followed_by(8);
    on_the_road(&mut world);
    let before = world.going();
    assert_eq!(
        go_with(&mut world, &company[..6]),
        Err(CommandError::TooManyToGo)
    );
    let player = world.player_id().unwrap();
    assert_eq!(
        go_with(&mut world, &[player]),
        Err(CommandError::NotInParty(player))
    );
    let stranger = world.people.iter().position(|p| !p.in_party).unwrap();
    let stranger = PersonId(stranger as u32);
    assert_eq!(
        go_with(&mut world, &[stranger]),
        Err(CommandError::NotInParty(stranger))
    );
    assert_eq!(world.going(), before, "a refusal changes nothing");
    // The same name twice is one person.
    let twice = [company[0]; 7];
    go_with(&mut world, &twice).unwrap();
    assert_eq!(world.going(), [player, company[0]]);
    go_with(&mut world, &[]).unwrap();
    assert_eq!(world.going(), [player]);
}

#[test]
fn someone_who_never_fights_is_kept_off_the_field() {
    let (mut world, company) = followed_by(2);
    on_the_road(&mut world);
    let never = DebugCommand::SetFights {
        person: company[1],
        fights: false,
    };
    world.apply(Command::Debug(never)).unwrap();
    assert!(world.going().contains(&company[1]));
    assert!(!fight(&mut world).contains(&company[1]));
    // Those who hang back share the deed of a fight that is won.
    let deeds = |world: &World, id: PersonId| {
        let sheet = world.person(id).unwrap().sheet.as_ref().unwrap();
        sheet.deeds.len()
    };
    let before = deeds(&world, company[1]);
    win(&mut world);
    assert_eq!(deeds(&world, company[1]), before + 1);
}

#[test]
fn whoever_stayed_behind_earns_no_deed() {
    let (mut world, company) = followed_by(7);
    on_the_road(&mut world);
    let chosen = &company[..5];
    go_with(&mut world, chosen).unwrap();
    fight(&mut world);
    win(&mut world);
    let deeds = |id: &PersonId| {
        let sheet = world.person(*id).unwrap().sheet.as_ref().unwrap();
        sheet.deeds.len()
    };
    let first = deeds(&chosen[0]);
    assert!(first > 0);
    assert!(company[5..].iter().all(|id| deeds(id) < first));
}

#[test]
fn a_full_five_never_turns_anyone_away() {
    let (mut world, _) = followed_by(GO_WITH);
    let before = world.going();
    let recruit = world.people.iter().position(|p| {
        !p.in_party && !p.dead && p.sheet.as_ref().is_some_and(|s| !s.role.is_player())
    });
    let person = PersonId(recruit.unwrap() as u32);
    let join = DebugCommand::JoinParty { person };
    world.apply(Command::Debug(join)).unwrap();
    assert!(world.party_ids().contains(&person));
    assert_eq!(world.going(), before);
    // Somebody else leaving does not send them out unasked.
    let leave = DebugCommand::LeaveParty { person: before[1] };
    world.apply(Command::Debug(leave)).unwrap();
    assert!(!world.going().contains(&person));
}

#[test]
fn in_a_town_the_rest_are_out_of_reach() {
    let (mut world, company) = followed_by(9);
    let (five, rest) = company.split_at(5);
    stand_at(&mut world, SiteKind::Gate);
    go_with(&mut world, five).unwrap();
    assert!(rest.iter().all(|id| world.nearby_npcs().contains(id)));
    // Too many for the inn's beds.
    stand_at(&mut world, SiteKind::Inn);
    assert!(five.iter().all(|id| world.nearby_npcs().contains(id)));
    assert!(!rest.iter().any(|id| world.nearby_npcs().contains(id)));
    assert_eq!(go_with(&mut world, rest), Err(CommandError::CompanyApart));
    let page = world.company_page().unwrap();
    let who_goes = |choice: &&CaptiveOption| matches!(choice.command, Command::GoWith { .. });
    let mut going = page.choices.iter().filter(who_goes);
    assert!(going.all(|choice| choice.why_not.is_some()));
}

#[test]
fn those_with_no_bed_sleep_outside() {
    for (others, outside) in [(7, 0), (8, 3)] {
        let (mut world, company) = followed_by(others);
        stand_at(&mut world, SiteKind::Inn);
        for id in &company {
            let sheet = world.people[id.index()].sheet.as_mut().unwrap();
            (sheet.fatigue, sheet.road_rest_debt) = (30, true);
        }
        let player = world.player_id().unwrap();
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        sheet.carry(varif_core::Item::supply(varif_core::ItemType::Copper, 500));
        world.apply(Command::Sleep).unwrap();
        let tired = company.iter().filter(|id| {
            let sheet = world.person(**id).unwrap().sheet.as_ref().unwrap();
            sheet.road_rest_debt
        });
        assert_eq!(tired.count(), outside, "{others} follow");
    }
}

#[test]
fn those_who_stayed_are_friends_outside() {
    let (mut world, company) = followed_by(7);
    on_the_road(&mut world);
    go_with(&mut world, &company[..2]).unwrap();
    let hold = DebugCommand::Capture {
        kind: CaptorKind::Robbers,
        by: None,
        away: vec![],
    };
    world.apply(Command::Debug(hold)).unwrap();
    let held = world.captivity.as_ref().unwrap();
    assert_eq!(held.with, company[..2]);
    assert_eq!(held.away, company[2..]);
}

/// A save from before the split has nobody told to stay, and is written the
/// same way.
#[test]
fn an_old_save_has_everyone_go() {
    let (world, _) = followed_by(4);
    let text = ron::to_string(&world).unwrap();
    assert!(!text.contains("stays_back"));
    let world: World = ron::from_str(&text).unwrap();
    assert_eq!(world.going(), world.party_ids());
}

#[test]
fn the_page_offers_each_change_and_makes_it() {
    let (mut world, company) = followed_by(6);
    on_the_road(&mut world);
    go_with(&mut world, &company[..5]).unwrap();
    let page = world.company_page().unwrap();
    let changes = |c: &&varif_core::CaptiveOption| matches!(c.command, Command::GoWith { .. });
    assert_eq!(page.choices.iter().filter(changes).count(), 6);
    // Three errands each for the five and for the one who stays.
    assert_eq!(page.choices.len(), 6 + 2 * 3);
    assert!(page.choices[5].why_not.is_some(), "five go already");
    world.apply(page.choices[0].command.clone()).unwrap();
    assert!(!world.going().contains(&company[0]));
    let page = world.company_page().unwrap();
    assert!(page.choices[5].why_not.is_none());
    world.apply(page.choices[5].command.clone()).unwrap();
    assert!(world.going().contains(&company[5]));
}
