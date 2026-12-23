# Wards and the night watch

Track P, step P6 of the 21 Dec 2026 implementation plan. The design is "Rites
and Wards (Design)" in Notion, approved by Casimir on 21 Dec.

**Done when:** a fighter can ward a companion beside them, roaming wraiths stay
out of a watched camp and out of one at a leaguestone, a haunting spirit still
comes, and older saves load.

## What changes

- `Order::CallName { target }`, beside `Order::Ward` rather than a target on
  it, so plans in older saves still read. It takes as long as a ward. When it
  completes, a companion on their feet and Engaged with the caller holds the
  ward. Plans that name a foe are refused.
- `Command::SetWatch { watcher }` and `World.watcher`, from making camp to
  packing up. `World::camp_is_warded` is the one place that says whether
  wraiths keep out.
- `World.fire_until`, because the night's wood is spent before the night
  passes: the last of it still keeps the watch until the party wakes.
- `World.leaguestones`, read from each road in `roads.ron`. `Road` stays small
  and `Copy`. A save from before this has no stones.
- Roaming wraiths shy from a warded camp as animals do from any camp.
- `haunt_attack` opens as before, with a ward on each of the party when the
  camp is warded.

## Numbers

From the design: the stone is a day north of Yhlgrym, and the watcher recovers
nothing. PLACEHOLDER: a day is 8 leagues, a stone reaches half a league, and
embers last an hour.

## Tests

`crates/varif-core/tests/night_watch.rs`, `roam.rs` and
`spirits_and_mounts.rs`, and the buttons in `crates/varif-bevy/src/render`.
