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

This is active work in progress. The playable game is built in **Bevy 0.20** (`varif-bevy`), while `varif-gui` (egui) is frozen and `varif-cli` remains the rules tester. All rules stay in the engine-free `varif-core`; Bevy only renders the world and sends commands.

What is built on `main` (on placeholder art):
- **Playable World Space Phases A–F (steps 1–24):** strategic travel across the Neck, real-time and turn-based town walking, scheduled NPCs, branching dialogue, crossings and lazy NPC replanning, and the Bevy authoring editor (`People`, `Factions`, `World`, `Map`, `Schedule timeline`, `Town painter`, and `Quests`).
- **Faction hierarchy, crimes and quests:** full 192 zdy Umbara → Pynumbra → Province → County hierarchy, Lines, role sets, and crime ledger in `data/factions.ron`; branching quest state machines and dynamic dialogue topics in `varif-core` and the editor (`data/quests/` is still empty — see [`example-gate-word.ron`](varif-game/docs/quests/example-gate-word.ron)).
- **Character combat and NPC combat AI (C0–C8):** simultaneous 6-sub-step rounds, predictive reach-zone/habit/morale/pack AI planner, a placeholder fight screen in Bevy, 10 mob species in `data/mobs/`, per-faction defeat tables and lasting wounds, wraiths/kryptids/rites/wards/mounts, and haunting.
- **C2 walkable roads & generated ground — Phase G (steps 25–28):** unified world frame (744 cells per map pixel, 32×32 chunks), 16-bit height and indexed biome map loaders with the 12-biome table, deterministic 2× slice placeholder maps, and traced road shapes with drawn lengths for the slice roads.
- **C2 Phases H–J (steps 29–39):** deterministic chunk generation, roads and town stamps on the generated ground, dropping in to walk the road and pulling out, chunk streaming, and the editor's stamp and road tools.
- **Pixel Vista 3D view (steps 40 onward):** the 3D renderer with its outline passes, sky and light, far vista, strategy map, fights on the ground, stand-in towns and party, ground sculpting in the editor's Terrain mode, and saves (F5 and F9). The 2D view stays until step 62 and goes at step 72.
- **Fauna and the dev menu:** biome encounter tables (Mob0–Mob1), animals that roam, flee and hunt (Mob3), and a dev menu for testing by hand.
- **Art pipeline:** locked v2.3 palette (99 colours), Python palette checker/fixer, Grok Imagine prompt runner, and Bevy atlas packer in [`varif-art/tools/`](varif-art/tools/) with CI checks; in-game sprites and tilesets are still placeholders (`varif-game/assets/sprites/` is empty).

Next up: the rest of the Pixel Vista steps (through step 72, when the 2D view is removed), character creation in Bevy, Act I quests, and replacing the placeholder maps, town layouts and models with final art. The plan and findings of each step are in [`varif-game/docs/superpowers/plans/`](varif-game/docs/superpowers/plans/) and design specs in [`varif-game/docs/superpowers/specs/`](varif-game/docs/superpowers/specs/).
