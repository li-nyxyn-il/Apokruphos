use super::*;
use std::path::{Path, PathBuf};
use varif_core::{
    load_world_with_quests, read_factions_file, read_people_dir, read_quests_dir, read_world_dir,
    Blood, Bucket, Heritage, PersonFile, Sex, Tongue,
};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn data() -> NpcData {
    let text = std::fs::read_to_string(data_dir().join(NPC_DATA_FILE)).unwrap();
    parse_npc_data(&text).unwrap()
}

fn batch(params: &Params) -> Batch {
    generate(&data(), params, &Registry::default()).unwrap()
}

fn shentzlia(count: u32) -> Params {
    Params {
        count,
        ..Params::new("shentzlia", "yhlgrym")
    }
}

#[test]
fn the_data_file_has_no_problems() {
    assert_eq!(data().problems(), Vec::new());
}

/// NPC-05, decided 21 Dec 2026: these peoples have no name lists yet, so
/// nobody is generated from them.
#[test]
fn peoples_without_name_lists_are_left_out() {
    let data = data();
    let left_out = [
        Heritage::Vhinhili,
        Heritage::Yhlgori,
        Heritage::Yhlmahni,
        Heritage::Theylix,
        Heritage::Zechi,
    ];
    for heritage in left_out {
        assert!(data.regions.iter().all(|r| r.heritage != heritage));
        assert!(data.names.iter().all(|n| n.heritage != heritage));
    }
}

#[test]
fn the_same_seed_gives_the_same_batch() {
    assert_eq!(batch(&shentzlia(12)), batch(&shentzlia(12)));
}

#[test]
fn another_seed_gives_another_batch() {
    let other = Params {
        seed: 7,
        ..shentzlia(12)
    };
    assert_ne!(batch(&shentzlia(12)).npcs, batch(&other).npcs);
}

#[test]
fn a_small_batch_is_the_start_of_a_big_one() {
    let small = batch(&shentzlia(5));
    let big = batch(&shentzlia(20));
    assert_eq!(small.npcs[..], big.npcs[..5]);
}

#[test]
fn names_do_not_repeat_until_a_pool_runs_out() {
    let batch = batch(&shentzlia(12));
    let mut names: Vec<_> = batch.npcs.iter().map(|n| &n.person.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 12);
    assert!(batch.report.exhausted_pools.is_empty());
    assert_eq!(batch.report.duplicates, 0);
}

#[test]
fn keys_are_unique_and_avoid_taken_ones() {
    let first = batch(&shentzlia(1));
    let key = first.npcs[0].person.key.clone();
    let name = first.npcs[0].person.name.clone();
    let mut taken = Registry::default();
    taken.add(&key, "Somebody Else");
    let again = generate(&data(), &shentzlia(1), &taken).unwrap();
    // The same draws, so the same name, but the key moves aside.
    assert_eq!(again.npcs[0].person.name, name);
    assert_eq!(again.npcs[0].person.key, format!("{key}-2"));
}

#[test]
fn taken_and_reserved_names_are_never_drawn() {
    let first = batch(&shentzlia(1));
    let name = first.npcs[0].person.name.clone();
    let mut taken = Registry::default();
    taken.add("someone", &name);
    let again = generate(&data(), &shentzlia(30), &taken).unwrap();
    let data = data();
    for npc in &again.npcs {
        if !npc.meta.name_duplicate {
            assert_ne!(npc.person.name, name);
            let bare = npc.person.name.split(" the ").next().unwrap();
            assert!(
                !data.reserved.iter().any(|r| r == bare),
                "{bare} is reserved"
            );
        }
        assert!(!data.held_back.contains(&npc.meta.given));
    }
}

#[test]
fn a_pool_that_runs_out_is_reported_and_flagged() {
    // Shrink the Aphlian female pool to two names so a batch of six runs out
    // regardless of how large `npcs.ron` grows.
    let mut small = data();
    let mut kept = 0;
    small.names.retain(|n| {
        if n.heritage == Heritage::Aphlian && n.sex.fits(Sex::Female) {
            kept += 1;
            kept <= 2
        } else {
            true
        }
    });

    let params = Params {
        count: 6,
        sex: Some(Sex::Female),
        standing: Some(Standing::Line),
        ..Params::new("aphlora", "sthepenhall")
    };
    let batch = generate(&small, &params, &Registry::default()).unwrap();
    assert_eq!(batch.report.generated, 6);
    assert!(!batch.report.exhausted_pools.is_empty());
    assert_eq!(
        batch.report.duplicates,
        batch.npcs.iter().filter(|n| n.meta.name_duplicate).count() as u32
    );
    assert_eq!(batch.report.duplicates, 4);

    let stop = Params {
        on_exhaust: OnExhaust::Stop,
        ..params
    };
    let stopped = generate(&small, &stop, &Registry::default()).unwrap();
    assert!(stopped.report.stopped_early);
    assert_eq!(stopped.report.generated, 2);
}

#[test]
fn pinned_traits_hold_and_do_not_shift_other_draws() {
    let free = batch(&shentzlia(8));
    let pinned = batch(&Params {
        blood: Some(Blood::Blue),
        ..shentzlia(8)
    });
    for (a, b) in free.npcs.iter().zip(&pinned.npcs) {
        let (sa, sb) = (
            a.person.sheet.as_ref().unwrap(),
            b.person.sheet.as_ref().unwrap(),
        );
        assert_eq!(sb.blood, Blood::Blue);
        assert_eq!(sa.age, sb.age);
        assert_eq!(sa.akstada, sb.akstada);
        assert_eq!(sa.sex, sb.sex);
    }
}

/// NPC-06: sex is on the sheet, and agrees with how they are addressed.
#[test]
fn everyone_has_a_sex_on_their_sheet_that_fits_their_address() {
    let mut seen = std::collections::BTreeSet::new();
    for npc in &batch(&shentzlia(40)).npcs {
        let sex = npc.person.sheet.as_ref().unwrap().sex.expect("a sex");
        let expected: &[&str] = match sex {
            Sex::Female => &["Nivisi", "Hylvisi", "Visi"],
            Sex::Male => &["Nivaer", "Hylvaer", "Vaer"],
        };
        assert!(expected.contains(&npc.meta.address.as_str()));
        assert!(npc_file_text(npc, &shentzlia(40)).contains(&format!("sex: Some({sex:?})")));
        seen.insert(sex);
    }
    assert_eq!(seen.len(), 2);
}

/// NPC-08: everyone has words of their own for when the player leaves, even
/// with no topics asked for.
#[test]
fn everyone_has_one_farewell() {
    for region in ["aphlora", "maphlia", "shentzlia", "ptormia"] {
        let batch = batch(&Params {
            count: 30,
            topics: 0,
            ..Params::new(region, "yhlgrym")
        });
        for npc in &batch.npcs {
            let farewells: Vec<_> = npc
                .person
                .dialogue
                .iter()
                .filter(|l| l.bucket == Bucket::Farewell)
                .collect();
            assert_eq!(farewells.len(), 1, "{}", npc.person.key);
            let reply = &farewells[0].reply;
            assert!(!reply.trim().is_empty() && !reply.contains('{'), "{reply}");
        }
    }
}

#[test]
fn a_data_file_that_could_leave_someone_without_a_farewell_is_a_problem() {
    let plain = |l: &LineTemplate| l.kind == LineKind::Farewell && l.when == Gate::default();
    let mut gone = data();
    gone.dialogue.retain(|l| !plain(l));
    assert_eq!(gone.problems().len(), 1);

    let mut blank = data();
    let line = blank.dialogue.iter_mut().find(|l| plain(l)).unwrap();
    line.reply = " ".to_string();
    assert!(!blank.problems().is_empty());

    let mut wrong = data();
    let line = wrong.dialogue.iter_mut().find(|l| plain(l)).unwrap();
    line.bucket = Bucket::Follower;
    assert!(!wrong.problems().is_empty());

    let mut topic = data();
    let line = topic.dialogue.iter_mut().find(|l| plain(l)).unwrap();
    line.kind = LineKind::Topic;
    assert!(!topic.problems().is_empty());
}

#[test]
fn line_members_carry_the_line_and_commoners_a_role() {
    let line = batch(&Params {
        standing: Some(Standing::Line),
        marital: Some(Marital::Married),
        sex: Some(Sex::Male),
        ..shentzlia(4)
    });
    for npc in &line.npcs {
        let sheet = npc.person.sheet.as_ref().unwrap();
        assert!(npc.person.name.contains(" Dane") || npc.person.name.contains(" Plukur"));
        assert_eq!(npc.person.title, "Hylvaer");
        assert!(sheet.primary.key().starts_with("line-"));
        assert!(npc.meta.role.is_none());
    }
    let commoners = batch(&Params {
        standing: Some(Standing::Commoner),
        role: Some("farmer".into()),
        sex: Some(Sex::Female),
        ..shentzlia(4)
    });
    for npc in &commoners.npcs {
        assert!(!npc.person.name.contains(' '));
        assert_eq!(npc.person.title, "Farmer");
        assert_eq!(npc.meta.address, "Visi");
        assert_eq!(npc.meta.byname.as_deref(), Some("the farmer"));
        assert_eq!(npc.person.sheet.as_ref().unwrap().primary.key(), "ecumenci");
    }
}

#[test]
fn tongues_start_with_the_language_and_do_not_repeat() {
    let batch = batch(&Params {
        language: Some(Tongue::Ptormyk),
        also: vec![Tongue::Yhlgori, Tongue::Ptormyk],
        ..shentzlia(3)
    });
    let sheet = batch.npcs[0].person.sheet.as_ref().unwrap();
    assert_eq!(sheet.tongues, vec![Tongue::Ptormyk, Tongue::Yhlgori]);
    assert_eq!(batch.report.warnings.len(), 1);
    // The Ptormyk greeting is one the gate lets through.
    assert!(batch.npcs.iter().all(|n| !n.person.dialogue.is_empty()));
}

#[test]
fn bad_parameters_are_refused() {
    let d = data();
    let t = Registry::default();
    let bad = |p: Params| generate(&d, &p, &t).unwrap_err();
    assert_eq!(
        bad(Params::new("nowhere", "yhlgrym")),
        GenError::UnknownRegion("nowhere".into())
    );
    assert_eq!(bad(shentzlia(0)), GenError::BadCount(0));
    assert_eq!(
        bad(Params {
            age: (40, 20),
            ..shentzlia(1)
        }),
        GenError::BadAge(40, 20)
    );
    assert_eq!(
        bad(Params {
            role: Some("juggler".into()),
            ..shentzlia(1)
        }),
        GenError::UnknownRole("juggler".into())
    );
    assert!(matches!(
        bad(Params {
            key_prefix: "Gen!".into(),
            ..shentzlia(1)
        }),
        GenError::BadKeyPrefix(_)
    ));
}

#[test]
fn people_are_placed_at_a_site_that_suits_them() {
    use varif_core::SiteKind;
    let sites = vec![
        ("gate".to_string(), SiteKind::Gate),
        ("inn".to_string(), SiteKind::Inn),
        ("market".to_string(), SiteKind::Market),
    ];
    let keepers = batch(&Params {
        standing: Some(Standing::Commoner),
        role: Some("innkeeper".into()),
        sites: sites.clone(),
        ..shentzlia(4)
    });
    assert!(keepers
        .npcs
        .iter()
        .all(|n| n.person.site.as_deref() == Some("inn")));
    // No palace here, so a Line member goes to any site.
    let line = batch(&Params {
        standing: Some(Standing::Line),
        sites: sites.clone(),
        ..shentzlia(4)
    });
    assert!(line.npcs.iter().all(|n| n.person.site.is_some()));
    // A site named for the batch wins, and no sites means none.
    let named = batch(&Params {
        site: Some("gate".into()),
        sites,
        ..shentzlia(2)
    });
    assert!(named
        .npcs
        .iter()
        .all(|n| n.person.site.as_deref() == Some("gate")));
    assert!(batch(&shentzlia(2))
        .npcs
        .iter()
        .all(|n| n.person.site.is_none()));
}

#[test]
fn slugs_are_lower_case_words_joined_by_dashes() {
    assert_eq!(slug("Thanyel Plukur the Elder"), "thanyel-plukur-the-elder");
    assert_eq!(slug("  O'Brien  "), "o-brien");
}

#[test]
fn each_file_reads_back_as_the_same_person() {
    let batch = batch(&shentzlia(6));
    for npc in &batch.npcs {
        let text = npc_file_text(npc, &batch.params);
        assert!(text.starts_with("// Generated by `varif gen-npcs`"));
        let back: PersonFile = ron::from_str(&text).unwrap();
        assert_eq!(back, npc.person);
    }
}

/// The biggest risk in the design (Phase B): a batch must load in the game.
/// Every region's batch is added to the real world data and loaded the way
/// the game loads it.
#[test]
fn batches_load_into_the_real_world() {
    let dir = data_dir();
    let world_dir = dir.join("world");
    let text = read_world_dir(&world_dir).unwrap();
    let factions = read_factions_file(&world_dir).unwrap();
    let mut people = read_people_dir(&dir.join("people")).unwrap();
    let quests = read_quests_dir(&dir.join("quests")).unwrap();
    let before = people.len();
    let world = load_world_with_quests(&text, factions.as_deref(), &people, &quests).unwrap();
    let sites_of = |key: &str| {
        let place = &world.places[world.find_place(key).unwrap().index()];
        place
            .sites
            .iter()
            .map(|s| (s.key.clone(), s.kind))
            .collect::<Vec<_>>()
    };
    for (region, place) in [
        ("shentzlia", "yhlgrym"),
        ("maphlia", "sthepenhall"),
        ("aphlora", "sthepenhall"),
        ("ptormia", "sthepenhall"),
    ] {
        let params = Params {
            count: 8,
            // The game has generated people of its own under `gen`.
            key_prefix: "test".to_string(),
            sites: sites_of(place),
            ..Params::new(region, place)
        };
        let batch = batch(&params);
        for npc in &batch.npcs {
            people.push((npc.person.key.clone(), npc_file_text(npc, &params)));
        }
    }
    let world = load_world_with_quests(&text, factions.as_deref(), &people, &quests)
        .unwrap_or_else(|e| panic!("a generated batch did not load: {e}"));
    let generated = world
        .people
        .iter()
        .filter(|p| p.key.starts_with("test-"))
        .count();
    assert_eq!(generated, people.len() - before);
    // Every faction a generated person names is one the world knows.
    for person in world.people.iter().filter(|p| p.key.starts_with("test-")) {
        let sheet = person.sheet.as_ref().unwrap();
        assert!(
            world.faction(&sheet.primary).is_some(),
            "{}",
            sheet.primary.key()
        );
    }
}

#[test]
fn the_data_file_names_only_keys_the_world_has() {
    let dir = data_dir();
    let world_dir = dir.join("world");
    let text = read_world_dir(&world_dir).unwrap();
    let factions = read_factions_file(&world_dir).unwrap();
    let people = read_people_dir(&dir.join("people")).unwrap();
    let world = load_world_with_quests(&text, factions.as_deref(), &people, &[]).unwrap();
    let problems = data().world_problems(&world);
    assert_eq!(problems, Vec::new());
}

/// A registry holding everyone in `batch`.
fn registry_of(batch: &Batch) -> Registry {
    let mut registry = Registry::default();
    for npc in &batch.npcs {
        registry.add(&npc.person.key, &npc.person.name);
    }
    registry
}

#[test]
fn a_second_batch_with_the_same_seed_shares_no_key_or_name() {
    let first = batch(&shentzlia(10));
    let registry = registry_of(&first);
    let second = generate(&data(), &shentzlia(10), &registry).unwrap();
    assert_eq!(second.report.generated, 10);
    for npc in &second.npcs {
        assert!(!registry.has_key(&npc.person.key), "{}", npc.person.key);
        assert!(!registry.has_name(&npc.person.name), "{}", npc.person.name);
    }
}

/// The first batch uses up every name there is. A second then has nobody to
/// make, rather than repeating them.
#[test]
fn a_used_up_pool_leaves_people_out_rather_than_repeat_a_registered_name() {
    let params = Params {
        standing: Some(Standing::Commoner),
        ..shentzlia(400)
    };
    let first = batch(&params);
    assert!(first.report.duplicates > 0, "the pool should run out");
    let second = generate(&data(), &params, &registry_of(&first)).unwrap();
    assert_eq!(second.report.generated, 0);
    assert_eq!(second.report.left_out, 400);
    assert!(report_text(&second.report).contains("Left out 400"));
}

#[test]
fn a_registered_name_with_a_suffix_blocks_the_plain_name() {
    let params = Params {
        standing: Some(Standing::Line),
        age: (18, 30),
        ..shentzlia(1)
    };
    let plain = batch(&params).npcs[0].person.name.clone();
    let mut registry = Registry::default();
    let suffix = &data().suffixes[0].text;
    registry.add("elder", &format!("{plain} {suffix}"));
    let again = generate(&data(), &params, &registry).unwrap();
    assert_ne!(again.npcs[0].person.name, plain);
}

#[test]
fn the_registry_reads_a_people_folder() {
    let registry = Registry::read(&data_dir().join("people")).unwrap();
    assert!(registry.has_key("donold"));
    assert!(registry.has_name("Donold Audsen"));
    let missing = Registry::read(&data_dir().join("nobody-here")).unwrap();
    assert_eq!(missing, Registry::default());

    let dir = std::env::temp_dir().join(format!("varif-registry-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("bad.ron"), "not a person").unwrap();
    let error = Registry::read(&dir).unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(error.contains("bad.ron"), "{error}");
}

fn commoners(count: u32, sites: &[(&str, varif_core::SiteKind)]) -> Params {
    Params {
        standing: Some(Standing::Commoner),
        sites: sites.iter().map(|(k, s)| (k.to_string(), *s)).collect(),
        ..shentzlia(count)
    }
}

#[test]
fn a_job_is_drawn_only_where_there_is_a_site_for_it() {
    use varif_core::SiteKind;
    let sites = [("inn", SiteKind::Inn), ("farms", SiteKind::Landmark)];
    let drawn = batch(&commoners(60, &sites));
    let data = data();
    for npc in &drawn.npcs {
        let role = data.role(npc.meta.role.as_deref().unwrap()).unwrap();
        let site = npc.person.site.as_deref().unwrap();
        assert_eq!(site == "farms", role.key == "farmer", "{}", role.key);
        assert!(site == "farms" || role.sites.contains(&SiteKind::Inn));
    }
    // Where no role has a site, commoners are left out, never given one
    // that cannot stand there.
    let none = batch(&commoners(5, &[("well", SiteKind::Landmark)]));
    assert!(none.npcs.is_empty());
    assert_eq!(none.report.no_role, 5);
}

#[test]
fn a_job_repeats_only_once_every_other_is_given_out() {
    let open = data().roles.iter().filter(|r| !r.only_if_asked).count();
    let batch = batch(&commoners(open as u32 + 1, &[]));
    let mut roles: Vec<_> = batch.npcs.iter().map(|n| &n.meta.role).collect();
    let last = roles.pop().unwrap();
    assert!(roles.contains(&last));
    roles.sort();
    roles.dedup();
    assert_eq!(roles.len(), open);
}

#[test]
fn a_guard_is_made_only_when_asked_for() {
    let is_guard = |n: &Npc| n.meta.role.as_deref() == Some("guard");
    assert!(!batch(&commoners(100, &[])).npcs.iter().any(is_guard));
    let asked = Params {
        role: Some("guard".into()),
        ..commoners(3, &[])
    };
    assert!(batch(&asked).npcs.iter().all(is_guard));
}

/// Everyone with a trade can say something about it, and nobody answers one
/// question two ways.
#[test]
fn the_first_topic_is_the_trades_and_no_question_repeats() {
    let data = data();
    let batch = batch(&Params {
        topics: 4,
        ..commoners(80, &[])
    });
    for npc in &batch.npcs {
        let role = npc.meta.role.clone().unwrap();
        let first = &npc.person.dialogue[1];
        assert!(
            data.dialogue.iter().any(|l| l.kind == LineKind::Topic
                && l.when.role.contains(&role)
                && l.text == first.text),
            "{role}: {}",
            first.text
        );
        let mut asked: Vec<_> = npc.person.dialogue.iter().map(|l| &l.text).collect();
        let count = asked.len();
        asked.sort();
        asked.dedup();
        assert_eq!(asked.len(), count, "{}", npc.person.key);
    }
}

#[test]
fn a_line_for_one_town_is_heard_only_there() {
    let mut data = data();
    for line in data.dialogue.iter_mut() {
        if line.kind == LineKind::Topic {
            line.when.place = vec!["falls".to_string()];
        }
    }
    let topics = |place: &str| {
        let params = Params {
            place: place.to_string(),
            ..commoners(10, &[])
        };
        let batch = generate(&data, &params, &Registry::default()).unwrap();
        // Everyone has a greeting and a farewell.
        batch
            .npcs
            .iter()
            .map(|n| n.person.dialogue.len() - 2)
            .sum::<usize>()
    };
    assert_eq!(topics("yhlgrym"), 0);
    assert!(topics("falls") > 0);
}

#[test]
fn a_line_for_a_job_that_is_not_listed_is_a_problem() {
    let mut data = data();
    data.dialogue[0].when.role = vec!["juggler".to_string()];
    assert_eq!(data.problems().len(), 1);
}

#[test]
fn a_line_members_first_topic_is_about_the_lines() {
    let data = data();
    let members = batch(&Params {
        standing: Some(Standing::Line),
        ..shentzlia(30)
    });
    for npc in &members.npcs {
        let first = &npc.person.dialogue[1].text;
        assert!(data
            .dialogue
            .iter()
            .any(|l| l.when.standing == Some(Standing::Line)
                && l.text
                    .replace("{line}", npc.person.name.split(' ').nth(1).unwrap())
                    == *first));
    }
}
