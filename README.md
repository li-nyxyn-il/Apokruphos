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
| [`varif-game/`](varif-game/) | The game: a Rust workspace with the engine-free world model (`varif-core`), the playable world in Bevy (`varif-bevy`, with the editor for people, factions, the world and quests), a command-line rules tester (`varif-cli`), and authoring generators such as the NPC generator (`varif-gen`). See its [README](varif-game/README.md). |
| [`varif-master/`](varif-master/) | The lore of Varif as an Obsidian vault: the Ecumency, the Phionyx, peoples, regions, cities, eras, and every character grouped by Line. Start at [`Variff Home.md`](varif-master/Variff%20Home.md). |
| [`varif-art/`](varif-art/) | Visual reference and art pipeline: the style guide and locked v2.5 palette (`style/`), concept art and references (`references/`), mythic item icons (`items/`), the whiteboard script alphabet (`language/`), and Python validation, generation and atlas-packing tools (`tools/`). |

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
cargo run                 # walk the road at the command line (type `help`)
```

The first build takes a few minutes while the engine compiles.

The Bevy game also runs in a browser at <https://li-nyxyn-il.github.io/Apokruphos/>. It needs a desktop browser with WebGPU; phones are not a target.

Every push to `main` that touches `varif-game/` rebuilds it. The [game README](varif-game/README.md#playing-the-bevy-game) says how to play.

## Design principles of the world model

- **Engine-independent.** `varif-core` is a plain Rust library with no engine in it, so it can sit behind any front end.
- **One struct holds the whole state.** `World` is everything, and saving a game means writing it out (RON format).
- **Change goes through commands.** A front end calls `world.apply(command)` and gets back events, or an error that leaves the world unchanged.
- **Deterministic.** The seeded random number generator lives inside the world, so the same seed and the same commands always produce the same history.

A month is 50 days, so a year is 400 days. Other placeholder values, such as travel speeds, encounter chances, combat tuning numbers and the starting cast, are marked `ASSUMPTION` or `PLACEHOLDER` in the code and data. The [game README](varif-game/README.md#placeholders-to-replace) lists them.

## Browsing the lore

Open the repository root as a vault in [Obsidian](https://obsidian.md). The notes use `[[wikilinks]]`, so links and the graph view work there. GitHub shows the notes as plain Markdown.

## Status

Active work in progress. This section was last brought up to date on 23 Dec 2026, with `main` at PR #272.

The playable game is built in **Bevy 0.20** (`varif-bevy`). `varif-cli` remains the rules tester. All rules stay in the engine-free `varif-core`; Bevy only renders the world and sends commands. Everything runs on placeholder art: stand-in blocks for towns, and simple shapes for people and animals. The ground is Casimir's rough whole-world height sculpt, with a temporary biome map until he paints the real one.

### Where it stands

- **Engine:** the game is drawn with the Pixel Vista 3D renderer (chosen 13 Dec). The old 2D view still runs beside it, and is deleted at step 72. It is what opens unless you add `--view 3d`.
- **Moving around:** walking is free, on roads and off, not cell by cell. The grid is only for fights.
- **Pixel Vista roadmap (steps 40 to 72):**
  - Done: 40 to 48, 51, 52 (with capsule fighters), 56 to 61, 63 (with stand-in blocks) and 65 to 70.
  - Waiting on art or Casimir's sign-off: 49, 50, 53, 54, 55, 62 and 64. The golden-hour look of step 59 is accepted for now, with a second pass later.
  - Still to build: 71 (the slice route) and 72 (remove the 2D view).

### Built on `main`

- **The world:** strategic travel across the Neck, towns with scheduled NPCs and branching dialogue, chunk-generated ground with roads and town stamps, free walking, a compass, save and load (F5 and F9, on the desktop and in the browser), autosaves, and the sun's height following each place's latitude.
- **Roads:** the slice roads and 30 more traced to their drawn lengths, and drawn as one band on the ground.
- **Fights:** simultaneous 6-sub-step rounds fought on the 3D ground with a tactical camera, a predictive AI planner, fates after a fight, wounds, wraiths and haunting. Fights against foes holding a post now end, and the party wins 50% to 67% against each kind of foe over 1,000 simulated fights. There are ten weapons.
- **Creatures:** encounter tables for 10 biomes, off-road encounters from the biome underfoot, animals that wander, notice the party, flee or hunt, and mountain wraiths on foggy nights, drawn in 3D as stand-ins.
- **Your Pylgrym:** character creation in the 3D game, the quest journal (J), and levelling by first-time deeds, with skills, languages, Mythos and Divine Favor.
- **Trade:** the full coin ladder of copper, silver, gold and white gold, prices by place, travelling merchants, caravans, and stables that sell horses, oxen and wagons.
- **Rites and wards:** rites at temples, wards, and the rites used in fights.
- **Death and the law:** anyone can die, the Pylgrym included, with burial, vengeance, robbers, captives, arrest and courts.
- **Quests:** eleven so far: four in Sthepenhall, the initiation at Yhlgrym, Two Fires, and one each for five followers.
- **People and factions:** the full 192 zdy faction hierarchy with Lines, roles and a crime ledger, the governors, prefects and magistrates, an NPC generator that never repeats a name (also in the editor), Sthepenhall's five residents, and townspeople who wander near their posts while they idle.
- **Tools:** the Bevy editor (people, factions, world, map, schedules, town painter, quests, terrain sculpting, stamps and roads), a dev menu for testing by hand (F1), and an F3 frame-rate readout.
- **Light and weather:** sun, moon, lanterns and campfires with shadows, clouds, rain and snow, plants by biome, a first-person view, and a capture tool that measures the 3D view.
- **Web:** the browser build is about a third smaller (13 MB gzipped).
- **Art pipeline:** the locked v2.5 palette (102 colours) and the Python tools in [`varif-art/tools/`](varif-art/tools/). Models made in Blender can be imported and looked at in the game's own light (dev menu, World tab); the first is the saber Niaviopti. None is placed in the world yet, and there are no in-game sprites.

### Next

- **Pixel Vista:** step 71 (the slice route) and step 72 (remove the 2D view).
- **Waiting on art:** the CC0 humanoid, NPC kit and horse, Casimir's painted biome map (a temporary elevation map is in for now) and true-scale town layouts.
- **Waiting on writing:** the Act I main quests, the cold flame, and the real Divine Insights, Apokruphal teachings and scholars' texts, which are stand-ins for now.
- **Later:** a second pass on the golden-hour look.

The plan and findings of each step are in [`varif-game/docs/superpowers/plans/`](varif-game/docs/superpowers/plans/), and design specs are in [`varif-game/docs/superpowers/specs/`](varif-game/docs/superpowers/specs/).

## License

The code is open source under the [Apache License 2.0](LICENSE): you may use, change and share it, as long as you keep the credit in [`NOTICE`](NOTICE). The lore, story, art, music and game data are not covered, and all rights to them are reserved. [`LICENSES.md`](LICENSES.md) says what falls on each side.
