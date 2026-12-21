# A registry of used names, and Generate in the editor

Track F, step F2 of the 21 Dec 2026 implementation plan, and Phase E (steps
14 and 15) of the NPC Generation Pipeline design in Notion.

**Done when:** two batches with one seed share no key or full name, nobody is
overwritten, and the editor can preview and save a batch.

## What changes

- `varif-gen`: `Registry::read(people_dir)` collects every key and name in the
  people files, and `generate` takes it in place of `Taken`. The files are the
  registry, so there is no second list to keep in step.
- A registered name is never reused. When a pool has no other name left, the
  NPC is left out and counted in the report. Before, it got a repeated name.
  Repeats inside one batch still happen when a pool runs out, and are flagged.
- "Thanyel Plukur the Elder" also blocks "Thanyel Plukur".
- `Params::for_place` fills in the region and sites, for the CLI and editor.
- `varif gen-npcs` reads `data/people`, the cast and the `--out` folder.
- `--blood` takes only Red until the blood rules exist, and no name or region
  belongs to the Vhinhili, Yhlgori, Yhlmahni, Theylix or Zechi until they have
  name lists (NPC-05 and NPC-06, decided by Casimir on 21 Dec 2026). Sex as a
  real field is a PR of its own after this one.
- Editor: a **Generate** button in People mode opens a window with place,
  number and seed. Preview writes nothing. Save writes the ticked people as
  previewed, after checking that the world still loads with them.
- `varif-bevy` depends on `varif-gen` through the `editor` feature only, so the
  web build leaves it out.

## Tests

- `varif-gen`: the second batch shares nothing with the first; a used-up pool
  leaves people out; suffixes; reading a folder, a missing one and a bad file.
- `varif-cli`: two runs into one folder make new people and change no file.
- Editor: preview writes nothing, save writes only the ticked, a key taken
  since the preview stops the save, and a batch joins the real data.
