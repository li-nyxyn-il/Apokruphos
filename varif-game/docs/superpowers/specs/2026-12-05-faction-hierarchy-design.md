# Faction hierarchy, roles and crimes: design

[[apokruphos-documents-hub]]

Date: 2026-12-05. Status: every open question answered (see "Decided");
awaiting the author's approval to build. No code changes until then.

## Intent

Factions today are a flat table (`data/factions.ron`, `varif-core/src/faction.rs`):
a key, a name, a joinable flag, one optional head, and a directed hostility
table. The author wants them to carry the political shape of the Umbara:

- **One faction for each Line** of the Polipolyssia (the Lines database of
  the Varif wiki, 28 today).
- **One faction for each political unit**: every Pynumbra, province and
  county.
- **Roles inside a faction**, such as citizen, guard and magistrate for a
  county. A role is assigned to members. Some roles are **unique** (one
  holder at most), some are not. **The faction head becomes a role**, so the
  head system folds into the role system.
- **Subfactions.** A county is a subfaction of its province, a province of
  its Pynumbra, and every Pynumbra of the **Umbara**.
- **Crimes tracked per faction**, by the role of the victim: killing a
  citizen of Klate is recorded by the Klate County faction.
- **Hostility moves through the tree.** A crime against Klate also costs the
  offender standing with Floyde, and through Floyde with Maphlia. It also
  flows down: a crime against Floyde lowers Klate's view of the offender,
  though only Floyde records it.
- **Crimes stay on the books, anger fades.** A crime is tracked until it is
  pardoned or paid. The hostility it causes fades with time.
- **Active and inactive factions.** Every faction has a flag saying whether it
  is in play now. As the world changes, some factions fade and others come
  into play.

This fits the world's own logic: the Umbara is a society of records ("The
Line carries the blood, not the blood the Line"), so a faction's memory of
what you did to its people is a ledger, not a mood.

## Goals

1. Factions gain a **kind** (Umbara, Line, Pynumbra, Province, County,
   Other), an optional **parent**, a list of **roles**, and an **active**
   flag.
2. Roles are defined once in **role sets** (county, province, Pynumbra,
   Line) and shared by every faction of that kind, with per-faction extras.
3. Each role is **unique** or **open**, and carries a **weight** used when a
   holder is the victim of a crime.
4. One role per faction is the **head role**. `World::head_of` keeps working
   and reads it. `IsFactionHead` in dialogue keeps working.
5. One role per faction can be the **default role**: a member with no role
   assigned holds it (a Klate member with no role is a citizen). This avoids
   assigning "citizen" to every townsperson by hand.
6. A **crime ledger** in the saved world: who did what to whom, as which
   role, recorded by which faction.
7. **Effective hostility** of a faction toward the offender's faction is its
   table value minus the faded weight of crimes against it and, at a
   discount, against its subfactions and its ancestors.
8. All of it is data, edited in the Factions mode of the editor, and loads
   with the same checks as today.

## Non-goals (for this pass)

- Witnesses, investigation, bounties, guards reacting in real time, arrest,
  fines, jail. The ledger is built so these can attach later (see "Later").
- Combat itself. Killing goes through a `RecordCrime` command; whatever
  later system decides a death has happened calls it.
- The Act 2 and Act 3 meaning of offices (taxes, levies, succession wars).
  Roles only exist, are held, and are weighed.
- Generating NPCs to fill roles. Roles can be empty.

## Anti-goals (a failure even if it technically works)

- An existing save, `factions.ron`, a people file or a dialogue tree stops
  loading. `head: "donold"` in the factions file and `heads` in a save must
  keep loading.
- A crime is counted twice up the tree (a Klate citizen who is also listed
  directly in Floyde must not cost double at Maphlia).
- A cycle in the parent links hangs the loader or the hostility sum.
- Hostility leaves the 0 to 100 range.
- The factions file becomes one unreadable 4,000-line file.

## Constraints (from the existing code)

- `varif-core` stays engine-free; editor UI stays in `varif-bevy`.
- Every live change goes through `World::apply` and returns events, as
  `SetFactionHead` and `SetHostility` do today.
- `BTreeMap` and `Vec` only, for determinism.
- New serialized fields use `#[serde(default)]`.
- A save is authoritative for its own factions (2026-11-27 factions design).
  The new parent links, roles, holders and crimes are saved with the world.
- `player` stays special: followers carry it and standing is measured
  toward it.
- **Naming clash:** `character::Role` already exists (Player or Npc). The new
  type is `FactionRole`, with `RoleId` for its key. "Role" in this document
  always means a faction role.

## What gets created

Counts come from `varif-master/Regions/Umbara/Umbara.md` and the Notion
Lines database (which match).

| Kind | Count | Key form | Example |
|---|---|---|---|
| Umbara | 1 | `umbara` | the Grymsol Elohaim's realm, root of the tree |
| Line | 28 | `line-<name>` | `line-field`, `line-price`, `line-audsen` |
| Pynumbra | 11 | `pynumbra-<name>` | `pynumbra-maphlia` |
| Province | 28 (2 unnamed in Kaskaedia) | `province-<name>` | `province-floyde` |
| County | 73 named | `county-<name>` | `county-klate` |
| Other | the 8 existing | unchanged | `ecumenci`, `bandit`, `player`, `drakonyk`… |

The prefixes keep a county and a city or region with the same name apart
(Klate the city, Klate County, Maphlia the region, Maphlia the Pynumbra) and
make the editor's list sortable by kind.

**Lines:** Aiken, Audsen, Aulden, Belravi, Blume, Burch, Dane, Dezmynd,
Dwyte, Field, Gjurl, Grymsyhl, Hastings, Ihryl, Jahne, Jhoryll, Khaz, Krete,
Leyd, Morwen, Mydghast, Plukur, Price, Ptorhan, Reid, Sale, Skyf, Wren.

The existing `audsen` faction ("Audsen Line") becomes `line-audsen`. Its old
key keeps loading as an alias, the same way `Audsen` loads today.

**The Maphlia tree, as an example** (the slice the game starts in):

```
umbara
└── pynumbra-maphlia   (and the other Pynumbri beside it)
├── province-phorva     county-vyle, county-rhait, county-mpahlamar, county-uvyla
├── province-ainaies    county-sthepenhall, county-hylhani, county-pheo
├── province-floyde     county-klate, county-rythen, county-ayn
└── province-khamperey  county-korvus, county-iden, county-seawalt,
                        county-khamper, county-dannon
```

Provinces with no named counties (Lhokshe, Reim, Sekaentia, Veras) get a
province faction with no children. Krysthishi gets a Pynumbra faction with no
children. They fill in when the lore does.

## Data model

### Faction (in `faction.rs`)

```rust
pub struct Faction {
    pub id: FactionId,
    pub name: String,
    pub joinable: bool,
    pub notes: String,
    // new:
    pub kind: FactionKind,              // Umbara | Line | Pynumbra | Province | County | Other
    pub parent: Option<FactionId>,      // the superfaction, if any
    pub roles: Vec<FactionRole>,        // resolved: role set + extras
    pub head_role: Option<RoleId>,
    pub default_role: Option<RoleId>,
    pub parent_share: Percent,          // how much of its grievance reaches the parent
    pub child_share: Percent,           // how much of its grievance reaches each child
}

pub struct FactionRole {
    pub key: RoleId,          // "prefect", "citizen"
    pub name: String,         // "Prefect"
    pub unique: bool,         // at most one holder
    pub weight: u32,          // crime weight multiplier, in percent (100 = 1×)
    pub notes: String,
}
```

### Role sets (proposed starting roles)

Drawn from the chain of office in the Worldbuilding Bible. Weights are
placeholders for the author to tune; head roles are unique.

| Set | Role | Unique | Weight | Notes |
|---|---|---|---|---|
| county | **Prefect** (head) | yes | 300 | "Prefects of counties and cities" |
| county | Magistrate | no | 200 | |
| county | Guard | no | 150 | |
| county | Senate's voice | yes | 200 | Maphlian cities only, as an extra |
| county | **Citizen** (default) | no | 100 | |
| province | **Governor** (head) | yes | 400 | Havil Audsen of Phorva |
| province | Right hand | yes | 300 | Ghlenn Jhoryll at Klate |
| province | Legionnaire | no | 150 | |
| province | Subject (default) | no | 100 | |
| umbara | **Grymsol Elohaim** (head) | yes | 1000 | on the Umbral Throne at Penhyla |
| umbara | Palatian | no | 200 | |
| umbara | Subject (default) | no | 100 | |
| pynumbra | **Grymsol Pynumbros** (head) | yes | 600 | Robert Field in Maphlia |
| pynumbra | Palatian | no | 200 | personal guard |
| pynumbra | Legionnaire | no | 150 | |
| pynumbra | Subject (default) | no | 100 | |
| line | **Patron** (head) | yes | 300 | "Matron" when held by a woman; display only |
| line | Heir | yes | 250 | |
| line | Hylvaer | no | 150 | married or ruling member; shown as Hylvisi for a woman |
| line | **Nivaer** (default) | no | 100 | unmarried member; shown as Nivisi for a woman |

A faction names its set and may add roles of its own (Senate's voice in
Maphlian counties) or override a weight.

### Membership and holders

Membership stays where it is: a character's `primary` and `secondary`
factions. A Klate townsman has `primary: "county-klate"`. Nothing else changes
on the sheet.

**Implicit membership up the tree.** A member of Klate counts as within Floyde
and Maphlia for questions like "is this person a Maphlian?", but is not listed
as a member of them. New helper: `World::is_within(person, faction)`, true when
the person belongs to the faction or any of its descendants. `belongs_to`
keeps its exact meaning.

**Holders live in the world, as heads do today.** `World::heads` becomes:

```rust
/// faction → role → holders. A unique role holds at most one person.
pub role_holders: BTreeMap<FactionId, BTreeMap<RoleId, Vec<PersonId>>>,
```

`head_of(f)` reads the holder of `f`'s head role. A role is held only by a
member of that faction (same rule as heads today). A person may hold several
roles in one faction (a Prefect who is also a Magistrate).

`role_of(person, faction)` returns the roles they hold there, or the default
role if they hold none and are a member.

### The factions folder

With ~150 factions the single file gets too long. Following the
`data/world/` split, factions move to a folder that the loader joins:

```
data/factions/
  roles.ron        the role sets
  other.ron        player, ecumenci, bandit, reilgyn, khaskylil, drakonyk, swords
  lines.ron        the 28 Lines
  maphlia.ron      the Pynumbra, its provinces and counties
  shentzlia.ron
  ptormia.ron
  ...              one file per Pynumbra
  hostility.ron    starting hostility, and default_hostility
```

`data/factions.ron` keeps loading if the folder is absent, so nothing breaks
before the split. An entry:

```ron
(
    key: "county-klate",
    name: "Klate County",
    kind: County,
    parent: "province-floyde",
    role_set: "county",
    extra_roles: [ (key: "senate-voice", name: "Senate's voice", unique: true, weight: 200) ],
    holders: { "prefect": ["oluydius-burch"] },   // person keys; optional
    notes: "Cities: Klate, Myvus, Vlenen.",
)
```

`head: "donold"` is still accepted and means "holder of the head role".

### Active and inactive factions

Every faction has `active: bool` (default `true`). The data file gives the
starting value; the live value is saved with the world, like hostility, and
changes through `Command::SetFactionActive { faction, active }`, which returns
`FactionActiveChanged`. A faction can start inactive and come into play later
(the Lines that rise in Acts 2 and 3), or fade (a Line that dies out).

What inactive means:

- It records **no new crimes**, and it is skipped when roles are assigned.
- Its **records stay**, and so do its members, roles and holders, so it can
  come back exactly as it was.
- It is still a node in the tree: grievance passes **through** it unchanged,
  so an inactive province does not cut a county off from its Pynumbra.
- Dialogue and the game's faction lists hide it; the editor shows it greyed.
- A new condition, `FactionActive(faction)`, lets dialogue and quests react.

### Places and jurisdiction

`Place` gains `county: Option<FactionId>`, the county faction the place lies
in (Klate → `county-klate`). The region field stays as geography. This is what
lets a crime with no victim (theft from a shop, trespass) find a faction later,
and lets a guard know whose law they keep.

## Crimes

### The record

```rust
pub struct CrimeRecord {
    pub id: CrimeId,
    pub kind: CrimeKind,             // data, see below
    pub offender: PersonId,
    pub victim: Option<PersonId>,
    pub faction: FactionId,          // the faction that records it
    pub victim_role: Option<RoleId>, // the role the victim held there, frozen at the time
    pub place: Option<String>,
    pub at: u64,                     // World::absolute_hour when it happened
    pub weight: u32,                 // kind severity × role weight, frozen at the time
    pub status: CrimeStatus,         // Open, Pardoned or Paid
}
```

Kept in `World::crimes: Vec<CrimeRecord>`, saved with the world.

**Crime kinds are data** (`roles.ron` or a `crimes.ron`), each with a
severity: e.g. murder 20, assault 8, theft 4, trespass 2. Placeholders.

### Who records it

When `Command::RecordCrime { kind, offender, victim, place }` is applied:

1. For **each faction the victim explicitly belongs to** (primary and
   secondary), one record is written, with the victim's role in that faction
   (or its default role).
2. **The county of the place** where it happened (`Place::county`) also
   writes one, unless it is already among the victim's factions. The victim
   holds no role there, so the record uses weight 100 % (an outsider). A crime
   with no victim (theft, trespass) is recorded by that county alone.
3. Inactive factions are skipped.
4. The record's weight is `severity × role weight / 100`.

So killing Elyssa Dane in Klate, a member of `county-klate` (citizen) and
`line-dane` (Hylvisi), writes two records: one in Klate, one in the Line of
Dane. Killing a Shentzi traveller in Klate writes one in Klate and one in the
traveller's own county. The Line
of Dane has no parent, so it ends there; Klate's climbs to Floyde and Maphlia.

Ancestors and descendants do **not** get records of their own. A crime
against Floyde is on Floyde's books only, even though Klate feels it. That is
what stops double counting.

**A record stays open until it is pardoned or paid**, however old it is.
`OpenCrimes` and any later bounty read open records, not faded hostility, so
an old murder still makes you wanted in Klate long after Klate has stopped
being angry about it.

### Fading

The hostility a record causes fades with its age; the record does not. Each
crime kind has a **half-life** in days (data, placeholder 60 days for murder,
14 for theft):

```
felt(record) = weight × 0.5 ^ (age_in_days / half_life)    (rounded down)
```

A pardoned or paid record is felt as 0 at once. Fading is computed from
`World::absolute_hour`, so nothing needs a tick to update it.

### Effective hostility

For a faction `F` and the faction `X` an offender is charged to:

```
own(F, X)  = Σ felt(r) over open records r of F charged to X

up(F, X)   = own(F, X) + Σ over children C of F:  up(C, X) × parent_share(C) / 100

down(F, X) = (own(P, X) + down(P, X)) × child_share(P) / 100,  where P is F's parent
             (0 for a root)

effective_hostility(F, X) = clamp(table(F, X) − up(F, X) − down(F, X), 0, 100)
```

`up` climbs from the descendants; `down` comes from the ancestors' **own**
grievance. A sibling's grievance does not come back down (a crime in Rythen
does not reach Klate through Floyde), so nothing echoes or counts twice.

With a 50 % share up and a 25 % share down, fresh crimes cost:

| Crime | Klate | Floyde | Maphlia | Umbara |
|---|---|---|---|---|
| Kill a citizen of Klate (20 × 100 %) | 20 | 10 | 5 | 2 |
| Kill the Prefect of Klate (20 × 300 %) | 60 | 30 | 15 | 7 |
| Kill the Governor of Floyde (20 × 400 %) | 20 (down) | 80 | 40 | 20 |

Each number then halves every half-life while the record is open.

`World::hostility_toward(from, toward)` returns the effective value. The table
value stays editable as the faction's base disposition, so a dialogue effect
that changes hostility and a crime that lowers it stay separate things. The
friendliness formula in `npc.rs` is unchanged; it reads the effective value
through `standing`.

**Charged to which faction:** the player's crimes are charged to `player`.
Everyone else's, **followers included**, are charged to their primary faction,
so a follower's crimes never count against the player. A follower whose
primary faction is `player` is charged to no faction: the record still exists
(they are wanted, and `OpenCrimes` sees it), but it moves no hostility. This
also means bandits killing Klate citizens lowers Klate toward `bandit`, for
free.

Computation: the tree is shallow (at most 4 levels) and the ledger is small,
so the sum is computed on read. If it ever shows in a profile, cache per
(faction, charged-to) and invalidate on `CrimeRecorded`.

## Commands, events, dialogue

| Command | Event | Notes |
|---|---|---|
| `AssignRole { faction, role, person }` | `RoleAssigned` | refuses non-members, and a unique role that is held |
| `RemoveRole { faction, role, person }` | `RoleRemoved` | |
| `SetFactionHead` (kept) | `FactionHeadChanged` (kept) | now assigns the head role |
| `RecordCrime { kind, offender, victim, place }` | `CrimeRecorded` × n | one per recording faction |
| `ResolveCrime { id, status }` | `CrimeResolved` | pardon or pay one record |
| `SetFactionActive { faction, active }` | `FactionActiveChanged` | |

Dialogue conditions: `HasRole { faction, role }`, `IsWithin(faction)`,
`FactionActive(faction)`,
`OpenCrimes { faction, cmp }` (counts the subtree, so a Maphlian guard can
know you are wanted in Klate). `IsFactionHead` stays.
Dialogue actions: `AssignRole`, `RemoveRole`, `RecordCrime`, `PardonCrimes { faction }`.

## Loader checks (new `DataError`s)

- A parent that is not a faction; a parent chain that loops.
- A Line whose parent is not a Line (Lines may have parent Lines, though none
  do yet).
- A County whose parent is not a Province, a Province whose parent is not a
  Pynumbra, a Pynumbra whose parent is not the Umbara (warn rather than
  refuse, so Other factions can nest freely).
- A crime kind with no half-life, or a half-life of 0.
- A role set that does not exist; two roles with one key in a faction.
- A head or default role that is not one of the faction's roles; a head role
  that is not unique.
- A holder who is not a person, not a member, or a second holder of a unique
  role.
- A place whose `county` is not a County faction.

## Editor (Factions mode)

- The list becomes a tree (Umbara ▸ Pynumbra ▸ province ▸ county), with
  Lines and Other as their own groups, a filter box, and inactive factions
  greyed with a toggle to hide them.
- The detail pane gains: kind, active, parent picker, both shares, role set, the role table (name,
  unique, weight, head, default), and holders per role picked from members.
- A read-only "Grievance" panel in the test pane: the live ledger and the
  effective hostility of each ancestor, to check weights by playing.
- The Role sets get their own small page.

## Build order (once approved)

1. Core types: kind, parent, roles, role sets, holders; `heads` migrates to
   the head role. Old files and saves load. Tests.
2. The factions folder and the generated faction data (Lines, the eleven
   Pynumbri with provinces and counties), with `ASSUMPTION` notes where the
   lore is open. `Place::county` filled for the places in `places.ron`.
3. Crime ledger, `RecordCrime`, effective hostility, the new dialogue
   conditions, fading, active flag. Tests on the Klate → Floyde → Maphlia
   numbers above, and on a record that fades but stays open.
4. Editor: tree list, roles, holders, grievance panel.

## Later (designed for, not built)

- **Witnesses:** a record gets `known_by: Vec<FactionId>` and only counts once
  a faction knows it, which ties into the player-knowledge pattern.
- **Bounties and fines:** a faction's open records become a price; paying a
  Magistrate marks them Paid.
- **Guards:** holders of an enforcer role turn hostile on sight above a
  grievance threshold.

## Decided (Casimir, 2026-12-05)

- **Hylvaer and Nivaer are roles** of the Line factions (shown as Hylvisi and
  Nivisi for women).
- **Hostility from crimes fades over time; the crimes stay tracked** until
  pardoned or paid.
- **Grievance flows down the tree** as hostility, but a crime against a
  superfaction is **not recorded** by its subfactions.
- **An Umbara faction sits above the Pynumbri.**
- **Every faction has an active flag**, since factions fade and come into play
  as the world changes.
- **The eleven Pynumbri of the wiki** each get a faction (Veryll, Verdan, Hale,
  Kaskaedia, Donnia, Reimhurst, Maphlia, Shentzlia, Ptormia, Hylwood,
  Krysthishi), all children of the Umbara. Aphlora stays a region only, not a
  faction.

- **Lines may have parent Lines.** None do yet, so every Line starts as a
  root.
- **A follower's crimes do not count against the player.** They are charged
  to the follower's own primary faction.
- **The county where a crime happens also records it**, as well as the
  victim's own factions.
