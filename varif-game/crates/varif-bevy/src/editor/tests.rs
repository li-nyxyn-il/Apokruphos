use super::logic::{scratch_dir, TEST_MAIN};
use super::*;
use std::fs;
use varif_core::{factions_file_text, parse_factions_file, FactionId};

fn state_in(dir: &Path) -> EditorState {
    EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf())
        .unwrap()
        .0
}

fn index_of(state: &EditorState, key: &str) -> usize {
    state.people.iter().position(|p| p.key == key).unwrap()
}

#[test]
fn saving_a_main_file_person_marks_it_saved_and_says_it_is_shadowed() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    let at = index_of(&state, "jhonnohj");
    assert!(state.is_unsaved_main_person(at));

    state.select(Some(at));
    state.people[at].sheet.as_mut().unwrap().age += 1;
    state.save();

    assert!(person_path(&dir, "jhonnohj").exists(), "{}", state.status);
    assert!(state.status.contains("world/cast.ron is now shadowed"));
    assert!(!state.is_unsaved_main_person(at));
    assert!(!state.edited[at]);
}

#[test]
fn renaming_a_saved_person_moves_the_file() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    let at = index_of(&state, "jhonnohj");
    state.select(Some(at));
    state.people[at].name = "Changed".to_string();
    state.save();
    assert!(person_path(&dir, "jhonnohj").exists(), "{}", state.status);

    state.people[at].key = "jonno-moved".to_string();
    state.dirty = true;
    state.save();

    assert!(
        person_path(&dir, "jonno-moved").exists(),
        "{}",
        state.status
    );
    assert!(!person_path(&dir, "jhonnohj").exists(), "{}", state.status);
    assert!(
        state.status.contains("jhonnohj.ron was removed"),
        "{}",
        state.status
    );
    assert!(!is_saved(&state.disk, "jhonnohj"));
    assert!(is_saved(&state.disk, "jonno-moved"));
}

#[test]
fn renaming_an_unsaved_main_file_person_says_the_main_entry_remains() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    let at = index_of(&state, "jhonnohj");
    state.select(Some(at));
    state.people[at].key = "jonno-moved".to_string();
    state.dirty = true;
    state.save();

    assert!(
        person_path(&dir, "jonno-moved").exists(),
        "{}",
        state.status
    );
    assert!(!person_path(&dir, "jhonnohj").exists());
    assert!(
        state
            .status
            .contains("entry for jhonnohj in world/cast.ron still exists"),
        "{}",
        state.status
    );
    assert!(!state.status.contains("until you Delete"));
}

#[test]
fn save_checks_for_itself_and_refuses_an_error() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    let at = index_of(&state, "jhonnohj");
    state.select(Some(at));
    state.refresh_problems();
    assert!(!state.has_error);

    // An edit this frame, not yet checked: Save must still refuse.
    state.people[at].at = "nowhere".to_string();
    state.dirty = true;
    state.save();

    assert!(state.has_error);
    assert!(!person_path(&dir, "jhonnohj").exists());
}

/// Deleting a main file person who was never saved does nothing; once
/// saved, Delete removes the file and brings back the original.
#[test]
fn deleting_a_main_file_person_restores_the_original_only_once_saved() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    let at = index_of(&state, "jhonnohj");
    let original = state.people[at].clone();
    state.select(Some(at));
    let count = state.people.len();
    state.delete();
    assert_eq!(state.people.len(), count);
    assert!(state.status.contains("nothing to delete"));

    state.people[at].name = "Changed".to_string();
    state.save();
    let count = state.people.len();

    state.delete();

    assert!(!person_path(&dir, "jhonnohj").exists());
    assert_eq!(state.people.len(), count);
    assert_eq!(state.people[at], original);
    assert!(state.is_unsaved_main_person(at));
    assert!(state.status.contains("back in the list"));
}

#[test]
fn a_new_person_is_dropped_by_delete_and_the_selection_moves() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    let count = state.people.len();

    state.new_person("yhlgrym", Some("gate"));
    assert_eq!(state.selected, Some(count));
    assert_eq!(state.people[count].key, "new-npc");
    state.new_person("yhlgrym", Some("gate"));
    assert_eq!(state.people[count + 1].key, "new-npc-2");

    state.select(Some(count));
    state.delete();
    assert_eq!(state.people.len(), count + 1);
    assert_eq!(state.selected, Some(count));
    assert_eq!(state.people[count].key, "new-npc-2");

    state.delete();
    assert_eq!(state.people.len(), count);
    assert_eq!(state.selected, Some(count - 1));
}

#[test]
fn a_duplicate_gets_a_new_key_and_saves_without_a_prior_check() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    let at = index_of(&state, "jhonnohj");
    state.select(Some(at));
    state.duplicate();

    let copy = state.selected.unwrap();
    assert_eq!(state.people[copy].key, "jhonnohj-copy");
    assert!(!state.from_file[copy]);
    assert!(state.edited[copy]);

    state.save();
    assert!(
        person_path(&dir, "jhonnohj-copy").exists(),
        "{}",
        state.status
    );
    assert!(!state.status.contains("shadowed"));
}

/// Broken people files do not stop the editor opening: they are set
/// aside, New and Duplicate skip their keys, and Save refuses them.
#[test]
fn new_and_duplicate_skip_a_set_aside_file_and_save_refuses_its_key() {
    let dir = scratch_dir();
    fs::create_dir_all(logic::people_dir(&dir)).unwrap();
    let new_path = person_path(&dir, "new-npc");
    let copy_path = person_path(&dir, "jhonnohj-copy");
    fs::write(&new_path, "not ron").unwrap();
    fs::write(&copy_path, "not ron either").unwrap();
    let plain = people_from(TEST_MAIN, None, &[]).unwrap().len();
    let mut state = state_in(&dir);
    let mut broken: Vec<&str> = state.broken.iter().map(|b| b.0.as_str()).collect();
    broken.sort_unstable();
    assert_eq!(broken, ["jhonnohj-copy", "new-npc"]);
    assert_eq!(state.people.len(), plain);
    assert!(state.status.contains("do not load"), "{}", state.status);

    state.new_person("yhlgrym", Some("gate"));
    assert_eq!(state.people[state.selected.unwrap()].key, "new-npc-2");

    let at = index_of(&state, "jhonnohj");
    state.select(Some(at));
    state.duplicate();
    assert_eq!(state.people[state.selected.unwrap()].key, "jhonnohj-copy-2");

    // Typing a set-aside stem into the key is refused and touches nothing.
    let chosen = state.selected.unwrap();
    state.people[chosen].key = "jhonnohj-copy".to_string();
    state.dirty = true;
    state.save();
    assert!(state.has_error);
    assert!(state
        .problems
        .iter()
        .any(|p| p.contains("jhonnohj-copy.ron")));
    assert!(state.status.contains("Not saved"));
    assert_eq!(fs::read_to_string(&copy_path).unwrap(), "not ron either");
    assert_eq!(fs::read_to_string(&new_path).unwrap(), "not ron");
}

#[test]
fn a_broken_main_file_is_an_error() {
    let dir = scratch_dir();
    assert!(EditorState::from_parts("nonsense".to_string(), None, dir.to_path_buf()).is_err());
}

#[test]
fn a_failed_reread_of_the_people_folder_is_reported() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    // A file where the folder should be makes the folder unreadable.
    fs::write(logic::people_dir(&dir), "not a folder").unwrap();
    let error = state.reload_disk().unwrap_err();
    assert!(error.contains("Could not re-read"));
}

#[test]
fn world_mode_saves_into_the_world_folder_and_the_other_modes_see_it() {
    use world_mode::WorldAction;
    let dir = logic::data_copy();
    let world_dir = dir.join("world");
    let (mut state, mut context) = EditorState::load(&world_dir).unwrap();
    assert_eq!(state.world.dir.as_deref(), Some(world_dir.as_path()));
    state.set_mode(Mode::World);
    state.run_world_action(WorldAction::New, &mut context);
    let at = state.world.place.expect("the new place is selected");
    state.run_world_action(WorldAction::NewRoadFrom(at), &mut context);
    state.refresh_world_problems();
    assert!(
        state.world.problems.errors.is_empty(),
        "{:?}",
        state.world.problems
    );

    state.run_world_action(WorldAction::Save, &mut context);

    assert!(state.status.starts_with("Saved"), "{}", state.status);
    assert!(!state.world.doc.is_dirty());
    assert!(context.places.iter().any(|(key, ..)| key == "place"));
    assert!(state.main_text.contains("\"place\""));
    // The people checks load against the saved world from now on.
    assert!(load_world_with(
        &state.main_text,
        state.factions_text.as_deref(),
        &state.disk
    )
    .unwrap()
    .find_place("place")
    .is_some());
}

/// World mode refuses a delete that something names, saying what, and
/// does not write a single world file.
#[test]
fn world_mode_refuses_a_named_delete_and_a_single_world_file() {
    use world_mode::WorldAction;
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    let mut context = EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf())
        .unwrap()
        .1;
    assert!(state.world.dir.is_none());

    // A refused delete says what names the row and changes nothing.
    state.run_world_action(WorldAction::SelectPlace(0), &mut context);
    state.run_world_action(WorldAction::Delete, &mut context);
    assert!(
        state.status.contains("cannot be deleted"),
        "{}",
        state.status
    );
    assert!(!state.world.doc.is_dirty());

    state.run_world_action(WorldAction::New, &mut context);
    state.run_world_action(WorldAction::Save, &mut context);
    assert!(state.status.contains("world folder"), "{}", state.status);
    assert!(state.world.doc.is_dirty());
}

#[test]
fn factions_mode_loads_factions_ron_beside_the_data_file() {
    // The real data folder, whose people files hold the factions' heads.
    let dir = logic::data_copy();
    let mut file = parse_factions_file(include_str!("../../../../data/factions.ron")).unwrap();
    file.factions.push(varif_core::FactionEntry {
        key: "zzz-extra".to_string(),
        name: "Extra".to_string(),
        ..Default::default()
    });
    fs::write(dir.join("first_leg.ron"), TEST_MAIN).unwrap();
    fs::write(dir.join("factions.ron"), factions_file_text(&file)).unwrap();
    let (state, context) = EditorState::load(&dir.join("first_leg.ron")).unwrap();
    assert_eq!(state.mode, Mode::People);
    assert_eq!(state.faction_doc.file, file);
    assert!(!state.faction_doc.is_dirty());
    assert!(context.factions.iter().any(|f| f.id.key() == "zzz-extra"));
}

#[test]
fn a_missing_factions_file_starts_from_the_legacy_four() {
    let dir = scratch_dir();
    let state = state_in(&dir);
    let keys: Vec<&str> = state
        .faction_doc
        .file
        .factions
        .iter()
        .map(|f| f.key.as_str())
        .collect();
    assert_eq!(keys, ["ecumenci", "bandit", "line-audsen", "player"]);
    let file = &state.faction_doc.file;
    assert_eq!(file.default_hostility, 50);
    assert_eq!(file.factions[0].hostility.get("bandit"), Some(&0));
    assert_eq!(file.factions[2].hostility.get("player"), Some(&70));
    assert!(!file.factions[3].joinable);
    assert!(!state.faction_doc.is_dirty());
}

#[test]
fn open_person_switches_mode_and_selects() {
    let dir = scratch_dir();
    let mut state = state_in(&dir);
    state.mode = Mode::Factions;
    let key = state.people[1].key.clone();
    state.open_person(&key);
    assert_eq!(state.mode, Mode::People);
    assert_eq!(state.selected, Some(1));
    state.mode = Mode::Factions;
    state.open_person("nobody-here");
    assert_eq!(state.selected, Some(1));
    assert!(state.status.contains("nobody-here"));
}

#[test]
fn saving_factions_refreshes_the_context() {
    let dir = scratch_dir();
    let (mut state, mut context) =
        EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
    let key = state.faction_doc.new_faction();
    let person = state.people.iter().position(|p| p.sheet.is_some()).unwrap();
    state.people[person]
        .sheet
        .as_mut()
        .unwrap()
        .secondary
        .push(FactionId::new(key.clone()));
    state.select(Some(person));
    state.refresh_problems();
    assert!(state.has_error, "the faction is not saved yet");

    state.save_factions(&mut context);
    assert!(dir.join("factions.ron").exists(), "{}", state.status);
    assert!(!state.faction_doc.is_dirty());
    assert!(state.factions_text.is_some());
    assert!(context.factions.iter().any(|f| f.id.key() == key));
    state.dirty = true;
    state.refresh_problems();
    assert!(!state.has_error, "{:?}", state.problems);
}

/// Renaming a faction with a saved member saves factions.ron and the
/// member together, and does so again on a second rename.
#[test]
fn renaming_a_faction_with_a_saved_member_saves_both_files_together() {
    let dir = scratch_dir();
    let (mut state, mut context) =
        EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
    // A person saved to disk, with the new faction as primary.
    let key = state.faction_doc.new_faction();
    state.save_factions(&mut context);
    let place = context.places[0].clone();
    let mut person = logic::blank_person("moved", &place.0, place.2.first().map(|s| s.0.as_str()));
    person.sheet.as_mut().unwrap().primary = FactionId::new(key.clone());
    logic::write_person(&dir, &person).unwrap();
    state.reload_disk().unwrap();
    state.people.push(person);
    state.from_file.push(false);
    state.edited.push(false);
    state.saved_key.push("moved".to_string());

    state.selected_faction = Some(key.clone());
    state.rename_to = "renamed".to_string();
    state.rename_faction();
    let at = index_of(&state, "moved");
    assert!(state.edited[at], "{}", state.status);
    state.faction_stale = true;
    state.refresh_faction_problems();
    assert_eq!(state.faction_problems, None);

    state.save_factions(&mut context);
    assert_eq!(state.status, "Saved factions.ron and 1 renamed person.");
    let factions = fs::read_to_string(dir.join("factions.ron")).unwrap();
    let people = varif_core::read_people_dir(&dir.join("people")).unwrap();
    load_world_with(TEST_MAIN, Some(&factions), &people).unwrap();
    let loaded = logic::people_from(TEST_MAIN, Some(&factions), &people).unwrap();
    let moved = loaded.iter().find(|p| p.key == "moved").unwrap();
    assert_eq!(moved.sheet.as_ref().unwrap().primary.key(), "renamed");
    assert!(!state.edited[at]);
    assert!(state.renamed_people.is_empty());
    assert!(context.factions.iter().any(|f| f.id.key() == "renamed"));
    assert_files_load(&dir, &state);

    // A second rename in the same session writes the member again.
    state.rename_to = "renamed-again".to_string();
    state.rename_faction();
    state.save_factions(&mut context);
    assert_eq!(state.status, "Saved factions.ron and 1 renamed person.");
    assert_files_load(&dir, &state);
    let people = varif_core::read_people_dir(&logic::people_dir(&dir)).unwrap();
    let moved = people.iter().find(|(stem, _)| stem == "moved").unwrap();
    assert!(moved.1.contains("renamed-again"), "{}", moved.1);
}

/// Writes a person who is a primary member of `faction` and adds them
/// to the editor's list as saved.
fn add_saved_member(state: &mut EditorState, context: &EditorContext, key: &str, faction: &str) {
    let place = context.places[0].clone();
    let mut person = logic::blank_person(key, &place.0, place.2.first().map(|s| s.0.as_str()));
    person.sheet.as_mut().unwrap().primary = FactionId::new(faction);
    logic::write_person(&state.data_dir, &person).unwrap();
    state.reload_disk().unwrap();
    state.people.push(person);
    state.from_file.push(false);
    state.edited.push(false);
    state.saved_key.push(key.to_string());
}

fn assert_files_load(dir: &Path, state: &EditorState) {
    assert!(is_saved(&state.disk, "moved"), "{}", state.status);
    assert!(state.broken.is_empty(), "{:?}", state.broken);
    let factions = fs::read_to_string(dir.join("factions.ron")).unwrap();
    let people = varif_core::read_people_dir(&logic::people_dir(dir)).unwrap();
    load_world_with(TEST_MAIN, Some(&factions), &people).unwrap();
}

/// A save of factions whose check fails writes no file at all: none is
/// made where there was none, and none that was there is changed.
#[test]
fn a_failed_check_writes_nothing() {
    let dir = scratch_dir();
    let (mut state, mut context) =
        EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
    let first = state.faction_doc.file.factions[0].key.clone();
    state.faction_doc.file.factions[0].key = "Bad Key".to_string();
    state.save_factions(&mut context);
    assert!(!dir.join("factions.ron").exists());
    assert!(!logic::people_dir(&dir).exists());
    state.faction_doc.file.factions[0].key = first;

    // A saved member of a faction that is then renamed, so a people file
    // would be written if the check let it through.
    let key = state.faction_doc.new_faction();
    state.save_factions(&mut context);
    add_saved_member(&mut state, &context, "moved", &key);
    let before = fs::read_to_string(person_path(&dir, "moved")).unwrap();
    let factions_before = fs::read_to_string(dir.join("factions.ron")).unwrap();

    state.selected_faction = Some(key.clone());
    state.rename_to = "renamed".to_string();
    state.rename_faction();
    state.faction_doc.file.factions[0].key = "Bad Key".to_string();
    state.save_factions(&mut context);

    assert!(state.status.starts_with("Not saved"), "{}", state.status);
    assert_eq!(
        fs::read_to_string(dir.join("factions.ron")).unwrap(),
        factions_before
    );
    assert_eq!(
        fs::read_to_string(person_path(&dir, "moved")).unwrap(),
        before
    );
    let names: Vec<_> = varif_core::read_people_dir(&logic::people_dir(&dir))
        .unwrap()
        .into_iter()
        .map(|(stem, _)| stem)
        .collect();
    assert_eq!(names, ["moved"]);
}

/// A state with a saved person who heads the faction `bandit`, with the
/// head either saved in `factions.ron` or only in the document.
fn state_with_head(dir: &Path, save_head: bool) -> (EditorState, EditorContext) {
    let (mut state, mut context) =
        EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
    add_saved_member(&mut state, &context, "chief", "bandit");
    state
        .faction_doc
        .set_head("bandit", Some("chief".to_string()));
    if save_head {
        state.save_factions(&mut context);
        assert!(!state.faction_doc.is_dirty(), "{}", state.status);
    }
    (state, context)
}

fn clear_head(state: &mut EditorState, context: &mut EditorContext, saved: bool) {
    state.faction_doc.set_head("bandit", None);
    if saved {
        state.save_factions(context);
        assert!(!state.faction_doc.is_dirty(), "{}", state.status);
    }
}

#[test]
fn a_head_cannot_be_renamed_saved_or_in_the_document() {
    for save_head in [true, false] {
        let dir = scratch_dir();
        let (mut state, mut context) = state_with_head(&dir, save_head);
        let at = index_of(&state, "chief");
        state.select(Some(at));
        state.people[at].key = "chief-moved".to_string();
        state.dirty = true;
        state.save();

        assert!(
            state.status.contains("heads") && state.status.contains("choose another head"),
            "{}",
            state.status
        );
        assert!(person_path(&dir, "chief").exists());
        assert!(!person_path(&dir, "chief-moved").exists());

        clear_head(&mut state, &mut context, save_head);
        state.dirty = true;
        state.save();
        assert!(
            person_path(&dir, "chief-moved").exists(),
            "{}",
            state.status
        );
        assert!(!person_path(&dir, "chief").exists(), "{}", state.status);
        if save_head {
            let factions = fs::read_to_string(dir.join("factions.ron")).unwrap();
            let people = varif_core::read_people_dir(&logic::people_dir(&dir)).unwrap();
            load_world_with(TEST_MAIN, Some(&factions), &people).unwrap();
        }
    }
}

#[test]
fn a_head_cannot_be_deleted_saved_or_in_the_document() {
    for save_head in [true, false] {
        let dir = scratch_dir();
        let (mut state, mut context) = state_with_head(&dir, save_head);
        let at = index_of(&state, "chief");
        state.select(Some(at));
        state.delete();
        assert!(
            state.status.contains("heads") && state.status.contains("choose another head"),
            "{}",
            state.status
        );
        assert!(person_path(&dir, "chief").exists());

        clear_head(&mut state, &mut context, save_head);
        let at = index_of(&state, "chief");
        state.select(Some(at));
        state.delete();
        assert!(!person_path(&dir, "chief").exists(), "{}", state.status);
    }
}

#[test]
fn a_rename_is_checked_without_the_old_file() {
    let dir = scratch_dir();
    let (mut state, context) =
        EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf()).unwrap();
    add_saved_member(&mut state, &context, "chief", "bandit");
    let at = index_of(&state, "chief");
    state.select(Some(at));
    state.people[at].key = "chief-moved".to_string();
    state.dirty = true;
    state.refresh_problems();
    assert!(!state.has_error, "{:?}", state.problems);
}
