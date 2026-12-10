# Step 8b: followers can leave

[[apokruphos-documents-hub]]

Roadmap step 8b (Casimir, 1 Dec 2026). Depends on step 5.

## Spec

- **Dismissal is dialogue only.** A new dialogue action, `Action::Dismiss`,
  sends the NPC away. It's refused (`NotFollowing`, so the whole choice
  fails and nothing changes) for anyone not in the party. There is no
  separate command.
- **The `dismissed` mark.** `Person::dismissed` is true while the person is
  a dismissed follower. A new condition, `Condition::Dismissed`, reads it, so
  a tree entry can open a re-recruit branch. That branch uses the existing
  `Recruit` action, and recruiting clears the mark (it means *currently*
  dismissed only).
- **What joining overwrites is set aside.** Joining (the `Recruit` command
  or action) saves `Person::before_joining`:
  - the role
  - the primary and secondary factions (joining adds the player's)
  - whether they were recruitable
  - the stored post (`at`, `site`)

  The `Recruit` action no longer sets `recruitable` itself, so the saved
  value is the real one.
- **Dismissal gives it back.**
  - The follower flag returns to what it was. The attitude earned while
    following is kept.
  - The factions, recruitable and the post are restored.
  - The schedule was kept while they followed and applies again.
- **Where they are afterwards.** `Person::stay` keeps them where they were
  dismissed until their schedule's current span ends; then the schedule
  places them, which is the roadmap's "until their schedule next moves
  them".
  - ASSUMPTION: someone with no schedule stays where they were dismissed.
  - Step 12a will send people home by road.
- **Followers from the start** (Donold) have nothing set aside. They only
  stop following, and stay where they were dismissed.
- `Event::Dismissed { person, at, on }`.
- **Saves.** The new fields are saved with the world and default for old
  saves, so a save taken while someone follows restores them the same way.
- **Editor.** The Bevy dialogue editor offers "Dismiss from the party" in the
  action picker and "Was dismissed" in the condition picker.

## Done when

A follower dismissed in another town gets back their old role, faction and
schedule. A save taken while they follow restores them the same way.

## Plan (TDD)

1. Failing tests in `crates/varif-core/tests/dismissal.rs`.
2. The fields, `join` and `dismiss` in the core, the action and condition,
   and the data checks.
3. Editor pickers, and the CLI and GUI event text.
4. `cargo test --workspace --locked`, a warning-free build, `check-data`, PR.
