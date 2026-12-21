# Apokruphos

[[apokruphos-documents-hub]]

A single-player, story-driven game set in the world of Varif. It blends grand strategy and RPG in a pixel-art rendering of the Viper's Neck and the lands beyond.

The game takes place around the time of Donold Audsen the Unifier and is planned in three acts:

1. **The Pylgrymage.** An RPG journey along the road. The camp is the hub for planning, talking with camp followers and keeping the journal. Towns are for trading, upgrades and quests. The road is where you explore and run into encounters, and the city temples are where the story happens.
2. **Intrigue.** Competing for power and influence across the Neck: alliances, courts and politics.
3. **Unification.** A campaign of war to conquer and unite the regions.

Act 1 is being built first, since it brings in most of the world, characters and systems the later acts use.

## What's in this repository

| Folder | What it holds |
|---|---|
| [`varif-game/`](varif-game/) | The game: a Rust workspace with the engine-free world model (`varif-core`), the playable world in Bevy (`varif-bevy`, with the editor for people, factions, the world and quests), a command-line rules tester (`varif-cli`), authoring generators such as the NPC generator (`varif-gen`), and a frozen egui window (`varif-gui`). See its [README](varif-game/README.md). |
| [`varif-master/`](varif-master/) | The lore of Varif as an Obsidian vault: the Ecumency, the Phionyx, peoples, regions, cities, eras, and every character grouped by Line. Start at [`Variff Home.md`](varif-master/Variff%20Home.md). |
| [`varif-art/`](varif-art/) | Visual reference and art pipeline: the style guide and locked v2.3 palette (`style/`), concept art and references (`references/`), mythic item icons (`items/`), the whiteboard script alphabet (`language/`), and Python validation, generation and atlas-packing tools (`tools/`). |

### Key lore documents

- [`Worldbuilding Bible.md`](varif-master/Worldbuilding%20Bible.md): the main reference for the world.
- [`A Pylgrym's Plight — Collated Whiteboard Notes.md`](varif-master/A%20Pylgrym's%20Plight%20%E2%80%94%20Collated%20Whiteboard%20Notes.md): story notes for the Pylgrymage.
- [`Dictionary.md`](varif-master/Dictionary.md): Varifian words and their meanings.
- [`eras/`](varif-master/eras/): ancient times, the Yhlgori conquest, the Audsen dynasty, the Pylgrym's Plight and the reunification wars.

## Running the game

You need Rust, which you can install from <https://rustup.rs>. Then:

```sh
cd varif-game
cargo test                # run the core and CLI tests
cargo bevy                # play: the Bevy game
cargo bevy -- --edit      # the editor: people, factions, the world and quests
cargo gui                 # the egui window (frozen; no new features)
cargo run                 # walk the road at the command line (type `help`)
```

The first build takes a few minutes while the engine compiles.

Both graphical front ends also run in a browser:
- the Bevy game (player-facing target) at <https://li-nyxyn-il.github.io/Apokruphos/>, in a desktop browser with WebGPU (phones are no longer a target for it);
- the frozen egui window at <https://li-nyxyn-il.github.io/Apokruphos/egui/>, which still works on phones.

Every push to `main` that touches `varif-game/` rebuilds them. The [game README](varif-game/README.md#playing-the-bevy-game) says how to play.

## Design principles of the world model

- **Engine-independent.** `varif-core` is a plain Rust library with no engine in it, so it can sit behind any front end.
- **One struct holds the whole state.** `World` is everything, and saving a game means writing it out (RON format).
- **Change goes through commands.** A front end calls `world.apply(command)` and gets back events, or an error that leaves the world unchanged.
- **Deterministic.** The seeded random number generator lives inside the world, so the same seed and the same commands always produce the same history.

A month is 50 days, so a year is 400 days. Other placeholder values, such as travel speeds, encounter chances, combat tuning numbers and the starting cast, are marked `ASSUMPTION` or `PLACEHOLDER` in the code and data. The [game README](varif-game/README.md#placeholders-to-replace) lists them.

## Browsing the lore

Open the repository root as a vault in [Obsidian](https://obsidian.md). The notes use `[[wikilinks]]`, so links and the graph view work there. GitHub shows the notes as plain Markdown.

## Status

Active work in progress. This section was last brought up to date on 21 Dec 2026, with `main` at PR #196.

The playable game is built in **Bevy 0.20** (`varif-bevy`). `varif-gui` (egui) is frozen and `varif-cli` remains the rules tester. All rules stay in the engine-free `varif-core`; Bevy only renders the world and sends commands. Everything runs on placeholder art: stand-in blocks for towns, capsules for people and placeholder maps.

### Where it stands

- **Engine:** the game is drawn with the Pixel Vista 3D renderer (chosen 13 Dec). The old 2D view still runs beside it until step 62 and is deleted at step 72.
- **Moving around:** overworld walking is free, not cell by cell. The grid is only for fights.
- **Pixel Vista roadmap (steps 40 to 72):**
  - Done: 40 to 48, 51, 52 (with capsule fighters), 56 to 61, 63 (with stand-in blocks) and 65 to 70.
  - Waiting on art or Casimir's sign-off: 49, 50, 53, 54, 55, 62 and 64, plus the golden-hour sign-off on step 59, which will use the new lighting.
  - Still to build: 71 (the slice route) and 72 (remove the 2D view).

### Built on `main`

- **The world:** strategic travel across the Neck, towns with scheduled NPCs and branching dialogue, chunk-generated ground with roads and town stamps, free walking, a compass, save and load (F5 and F9), and the sun's height following each place's latitude.
- **Roads:** the slice roads and 30 more traced to their drawn lengths.
- **Fights:** simultaneous 6-sub-step rounds fought on the 3D ground with a tactical camera, a predictive AI planner, fates after a fight, wounds, wraiths and haunting. Fights against foes holding a post now end, and the party wins 50% to 67% against each kind of foe over 1,000 simulated fights.
- **Creatures:** encounter tables for 10 biomes, off-road encounters from the biome underfoot, animals that wander, notice the party, flee or hunt, and mountain wraiths on foggy nights.
- **Your Pylgrym:** character creation in the 3D game, the quest journal (J), and the full coin ladder of copper, silver, gold and white gold.
- **People and factions:** the full 192 zdy faction hierarchy with Lines, roles and a crime ledger, the governors, prefects and magistrates, an NPC generator that never repeats a name (also in the editor), and Sthepenhall's five residents.
- **Tools:** the Bevy editor (people, factions, world, map, schedules, town painter, quests, terrain sculpting, stamps and roads), a dev menu for testing by hand (F1), and an F3 frame-rate readout.
- **Light:** the moon and the lighting data are in the core; the new lights aren't drawn yet.
- **Web:** the browser build is about a third smaller (13 MB gzipped).
- **Art pipeline:** the locked v2.3 palette (99 colours) and the Python tools in [`varif-art/tools/`](varif-art/tools/). There are no in-game sprites or models yet.

### Next

- **Lighting:** real lights over the pixel base, sun and moon shadows, lanterns and campfires, then drawn weather, a capture tool and a first-person view setting.
- **Creatures on screen:** drawing the roaming animals, once the new lighting lands.
- **Act I content:** Sthepenhall's first four quests (no quests ship yet), and small rulings such as Donold's faction, farewells, loading a save in the CLI and sex on the character sheet.
- **Retiring egui:** delete `varif-gui` and its `/egui/` web build, now that character creation is in the 3D game.
- **Code health:** the structural cleanups from the 18 Dec code review.
- **Design drafts first:** rites and wards, trade, levelling, and death and capture are drafted for Casimir before they are built.
- **Waiting on art:** the CC0 humanoid, NPC kit and horse, the Blender height sculpt, the real biome map and true-scale town layouts.

The plan and findings of each step are in [`varif-game/docs/superpowers/plans/`](varif-game/docs/superpowers/plans/), and design specs are in [`varif-game/docs/superpowers/specs/`](varif-game/docs/superpowers/specs/).
