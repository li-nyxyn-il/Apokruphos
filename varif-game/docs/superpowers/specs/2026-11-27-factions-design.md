# Factions as data, faction heads, and a faction editor: design

[[apokruphos-documents-hub]]

Date: 2026-11-27. Status: awaiting the author's approval.

## Intent

Varif will gain many factions: the bible already names categories
(High Lines, Low Lines, Warlords, Tribes) that will each hold many specific
factions. Today the factions are a fixed list of four written into the code
(`FactionId` in `varif-core/src/faction.rs`), with their starting hostility
in a `match`. The author wants to pay the overhead now so that adding a
faction means editing data, not code.

On top of that, two things are asked for:

- **A faction editor** in the Bevy editor. It is for adjusting hostility,
  seeing which NPCs are in each faction, and setting faction heads.
- **Faction heads**, a new system. A head is a specific NPC who will later
  be able to take faction-specific actions. Those actions are still to be
  decided, so this design only stores, validates and edits heads, and lets
  dialogue read them.

## Goals

- Factions are defined in a new data file, `data/factions.ron`. Each
  faction has a key, a name, whether the player can join it, an optional
  starting head, and its starting hostility toward the other factions.
- The four factions in the game today keep working: Ecumenci, Bandit,
  Audsen Line and Player. The four factions the design bible defines that
  the game lacks are added: **Reilgyn Crown**, **Khaskylil**,
  **Drakonyk Knights** and **Swords of the Birds** (the Palatians).
- Everything that names a faction refers to it by key: character sheets,
  dialogue conditions and actions, hostility and heads. The loader
  refuses an unknown key and says where it was found.
- A **faction head** for each faction, either one NPC or none. The data
  file gives the starting head. The live head is part of the saved world,
  so play can change it.
- A **Factions mode** in the Bevy editor, beside the people list. It lets
  the author:
  - list, create, rename and delete factions;
  - edit each faction's name and whether it can be joined;
  - set each faction's starting hostility toward every other faction, and
    every other faction's hostility toward it;
  - see its members, primary and secondary separately, and jump to any of
    them;
  - pick its head from its members.
- **Save** writes `data/factions.ron`. It is refused while there are
  errors, as person saves are.

## Non-goals

- The head's faction-specific actions. They are still to be decided. Only
  the data and a dialogue condition exist for now.
- Faction categories (High Lines, Low Lines, Warlords, Tribes) as a
  modelled concept. The author will add specific factions to them later.
  A category field can come later.
- Ecumenci orders as factions. They stay inside the Ecumenci for now.
- A visual hostility matrix or graph. The editor shows rows of numbers.
- Changing hostility rules (friendliness, buckets, the talk threshold).

## Anti-goals (a failure even if it technically works)

- An existing save, `first_leg.ron`, or a people file stops loading.
  Their faction names (`primary: Audsen`, `from: Ecumenci` in trees) must
  keep loading.
- The editor writes `first_leg.ron`, or loses its comments.
- A faction can be deleted while people, trees or heads still name it, so
  the next load fails.
- Iteration order of factions or hostility varies between runs, which
  would break determinism and saves.

## Constraints

- `varif-core` stays engine-free. All faction data, loading and checks
  live there. The editor's UI lives in `varif-bevy`.
- Every change to the live world goes through `World::apply` and returns
  events: hostility changes as today, and the new head changes.
- Use deterministic collections only (`BTreeMap`, `Vec`, never `HashMap`
  iteration).
- New serialized fields use `#[serde(default)]`.
- The `player` faction is special and must exist. Followers are given it,
  standing is measured toward it, and it can never be joined. The loader
  refuses a factions file without it.
- The CLI, the egui window and the web build all read the factions file.
  The web build embeds it, as it already does for the data file and
  people files.

## Approaches

- **A. Factions as data, referred to by key.** Chosen by the author:
  "There will be lots of added factions so I want to do any overhead now."
  Adding a faction is an edit to `factions.ron` or a click in the editor,
  and the editor can create and delete factions. The cost is a larger
  change now: `FactionId` stops being a fixed enum, every reference must
  be checked on load, and old names must keep loading.
- **B. Keep the fixed enum; move only hostility and heads to data.**
  Rejected. It is smaller now, but every new faction needs a code change
  and a rebuild, and the editor could never create a faction.

## Design

### The factions file (`data/factions.ron`, new)

One list of factions, in the order the editor and the game show them:

```ron
(
    factions: [
        (
            key: "ecumenci",
            name: "Ecumenci",
            joinable: true,
            head: None,                       // a person key, or None
            notes: "",                        // free text, kept by the editor
            // This faction's starting index toward others. 100 is least
            // hostile. Missing entries use the default below; itself is
            // always 100.
            hostility: { "bandit": 0, "player": 50, "audsen": 50,
                         "drakonyk": 0 },
        ),
        ...
    ],
    // The starting index between two factions the file says nothing about.
    default_hostility: 50,
)
```

- A key is `[a-z0-9_-]`, unique, and never blank. A name is never blank.
- The key `player` is fixed. It can't be renamed or deleted.
- `notes` is free text the editor shows and saves. The editor writes the
  whole file, so comments in it don't survive a save. The `ASSUMPTION`
  markers below therefore go in `notes`, not in comments.
- A head names a person by key. That person must have a sheet that holds
  the faction as primary or secondary.
- The table is directed, as today: A toward B is not B toward A.
- `default_hostility` exists so that a new faction does not need a row for
  every other one. Without it, adding the 30th faction would mean writing
  29 entries before the file loaded.

### Starting contents

The four current factions move over **with today's exact numbers** from
`starting_hostility`, so nothing in play changes. Those numbers are not
symmetric: the Player starts at 50 toward Bandits, the Ecumenci and the
Audsen Line at 0 toward them, and Bandits at 0 toward everyone. The four
new factions use the values below. Each has `ASSUMPTION` in its `notes`
for the author to tune in the editor:

| Faction (key) | Name | Joinable | Notable starting hostility |
| --- | --- | --- | --- |
| `reilgyn` | Reilgyn Crown | yes | toward `player` 50 |
| `khaskylil` | Khaskylil | yes | toward `player` 50 |
| `drakonyk` | Drakonyk Knights | yes | `ecumenci` toward them 0 and them toward `ecumenci` 0 (the church hunts them as heretics) |
| `swords` | Swords of the Birds | yes | toward `player` 50 |

Every pair the table doesn't name uses the default, 50. Between Bandits
and each new faction it is 0 both ways, which needs explicit entries.
The Player toward each new faction is the default, 50, as it is toward the
other open factions today.

No head is set to start with. No NPC in the data is a member of the new
factions yet.

### Core types

- `FactionId` becomes an owned key. It is a newtype over the faction's key
  string; whether it uses the string itself or an interned index is left
  to the builder. It must:
  - be serialized as its key;
  - **also deserialize from the old enum variant names** (`Ecumenci`,
    `Bandit`, `Audsen`, `Player`), mapping them to `ecumenci`, `bandit`,
    `audsen` and `player`. That keeps `first_leg.ron`, the people files and
    saves loading unchanged.
- `FactionId::PLAYER` (or a function) names the player faction. Code that
  needs it today (followers, standing, sandbox) uses it.
- `FactionId::ALL`, `name()`, `joinable()` and `starting_hostility()` move
  off the type. They become lookups on the world's faction table, because
  only the loaded data knows the list.
- `World` gains `factions: Vec<Faction>` (key, name, joinable), in file
  order. It is saved with the world.
- **A save is authoritative for its own factions.** This follows the
  author's earlier ruling that saves keep what they held when written:
  the same is already true of NPC trees. Loading a save never reads
  `factions.ron`. A save's factions, joinable flags, hostility and heads
  are the ones it was made with. Editing `factions.ron` affects new games
  only, so renaming or deleting a faction can't break a save.
- An old save with no `factions` field gets the four old factions:
  - keys `ecumenci`, `bandit`, `audsen` and `player`;
  - today's names and joinable flags;
  - its own hostility table, read in the old order.
- `World` gains `heads: BTreeMap<FactionId, PersonId>`, the live head of
  each faction that has one. It is saved, with a serde default.
- `Hostility` becomes a directed map keyed by `(from, toward)`. A pair that
  isn't in the map reads as the starting default, and a faction toward
  itself reads as 100. An old save's `indexes: [[u32; 4]; 4]` must load,
  read in the old `ALL` order (Ecumenci, Bandit, Audsen, Player).

### Loading and checks

`load_world` and `load_world_with_people` take the factions file too:
  - `load_world_with_factions(main, factions, people)`, or an extra
    parameter. The builder picks.
  - `read_people_dir`'s callers also read `factions.ron` beside the data
    file.

The loader refuses, naming the place:
- duplicate faction key, blank key or name, a key outside `[a-z0-9_-]`;
- a factions file without `player`, or with `player` joinable;
- a hostility entry naming an unknown faction, or one outside 0–100;
- a person's primary or secondary that names an unknown faction;
- a dialogue condition or action that names an unknown faction
  (`FactionHostility`, `ChangeHostility`, `IsFactionHead`);
- a head that is an unknown person, or not a member of the faction.

The editor calls the same checks, exposed from core, before saving.

### Faction heads at runtime

- `Command::SetFactionHead { faction, person: Option<PersonId> }` sets or
  clears a head. It refuses an unknown faction, an unknown person, or a
  person who is not a member. It emits `Event::FactionHeadChanged
  { faction, head: Option<PersonId> }`.
- `World::head_of(faction) -> Option<PersonId>`.
- A new dialogue condition, `Condition::IsFactionHead(FactionId)`. It is
  true when this NPC is that faction's live head. That lets trees react to
  heads before the head's actions exist.
- If a head stops being a member through play, they stay head until
  something changes it. Nothing in the game removes members yet, so this
  is only noted.

### The faction editor (`varif-bevy`)

- **Switching mode:** the editor's left panel gets two modes, **People**
  (today) and **Factions**.
- **Factions mode, left panel:** the list of factions with **New**,
  **Duplicate** and **Delete**, and the problems for the selected
  faction.
  - **New** makes `faction`, `faction-2` and so on, with the default
    hostility both ways and no head.
  - **Duplicate** copies the name with " (copy)" added, the joinable flag,
    the notes, and both directions of hostility. It gets a fresh unique
    key and no head. Members aren't copied, since membership lives on
    people.
- **Delete:**
  - It is refused, with the reasons, while any person, tree or head names
    the faction.
  - It also removes the faction's rows and columns from the hostility
    table.
  - `player` can't be deleted.
- **Selected faction:**
  - **Key**, **name**, **joinable**. `player` is shown but can't be made
    joinable. Renaming a key updates every reference in the editor's
    loaded people. Those people then need saving, and the editor lists
    them.
  - **Head:** a dropdown of "None" plus the faction's members.
  - **Members:** two lists, primary and secondary. A click opens that
    person in People mode.
  - **Hostility:**
    - Two columns of number fields, one row per other faction:
      "{this} toward {other}" and "{other} toward {this}".
    - A row still at the default shows it greyed, and has a button to
      reset it to the default.
    - The file-wide default is editable at the top.
- **Save** writes `data/factions.ron`. It never touches `first_leg.ron`.
  It is refused while there are errors.
- **Everywhere factions are picked:** the person's Factions tab, the
  condition and action editors, and the GUI's character creator. All of
  them list the loaded factions instead of the fixed four.

### Tests (core)

- `factions.ron` loads, and the four old factions keep today's numbers
  exactly.
- Old names load from a sheet, a tree and an old save's hostility table.
- Each refusal in "Loading and checks".
- The default and self (100) hostility.
- `SetFactionHead` sets, clears and refuses a non-member, and the head is
  saved and loaded.
- `IsFactionHead` holds only for the live head.
- Hostility and factions iterate in a fixed order.

Editor tests: create, rename (references follow), delete refused while
referenced, head limited to members, save refused on error.

## Builder's calls (made without the author; check these)

- The new factions' joinable flags and starting hostility, marked
  `ASSUMPTION`. In particular: Khaskylil is a women's order, and the
  Swords take only men who have walked the Path. Joinable is set to yes
  for both until the author says otherwise.
- `default_hostility` is 50, today's most common value.
- A head must be a member of the faction.
- The Player faction can have a head, like any other. Nothing sets one.
- Renaming a faction key rewrites references in the people the editor has
  loaded, but never in `first_leg.ron`. A reference there blocks the
  rename, with the reason.
- The editor's per-person Factions tab and the new Factions mode both
  exist.
- `FactionId` deserializes the four old enum names (`Ecumenci`, `Bandit`,
  `Audsen`, `Player`) forever, rather than migrating the data files' text.
  No other legacy spellings are accepted.
- A save keeps its own factions and never reads `factions.ron`. This
  follows the ruling on NPC trees.
- `notes` per faction replaces file comments, so the editor's whole-file
  save keeps them.
- New and Duplicate work as described in the editor section.
- `player` is a fixed key.

## Left to the builder

`FactionId`'s internal representation (string or interned index), the
loader's exact signature, the `Hostility` map's type, the egui layout of
Factions mode, and how the web build embeds `factions.ron`.
