# Faction hierarchy, roles and crimes: design

Date: 2026-12-05. Status: draft, awaiting the author's answers to the open
questions at the end. No code changes until it is approved.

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
- **Subfactions.** A county is a subfaction of its province, and a province
  of its Pynumbra.
- **Crimes tracked per faction**, by the role of the victim: killing a
  citizen of Klate is recorded by the Klate County faction.
- **Hostility climbs the tree.** A crime against Klate also costs the
  offender standing with Floyde, and through Floyde with Maphlia.

This fits the world's own logic: the Umbara is a society of records ("The
Line carries the blood, not the blood the Line"), so a faction's memory of
what you did to its people is a ledger, not a mood.

## Goals

1. Factions gain a **kind** (Line, Pynumbra, Province, County, Other), an
   optional **parent**, and a list of **roles**.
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
   table value minus the weight of crimes against it and, at a discount,
   against its subfactions.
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
| Line | 28 | `line-<name>` | `line-field`, `line-price`, `line-audsen` |
| Pynumbra | 11 (see open question 1) | `pynumbra-<name>` | `pynumbra-maphlia` |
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
pynumbra-maphlia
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
    pub kind: FactionKind,              // Line | Pynumbra | Province | County | Other
    pub parent: Option<FactionId>,      // the superfaction, if any
    pub roles: Vec<FactionRole>,        // resolved: role set + extras
    pub head_role: Option<RoleId>,
    pub default_role: Option<RoleId>,
    pub parent_share: Percent,          // how much of its grievance reaches the parent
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
| pynumbra | **Grymsol Pynumbros** (head) | yes | 600 | Robert Field in Maphlia |
| pynumbra | Palatian | no | 200 | personal guard |
| pynumbra | Legionnaire | no | 150 | |
| pynumbra | Subject (default) | no | 100 | |
| line | **Patron** (head) | yes | 300 | "Matron" when held by a woman; display only |
| line | Heir | yes | 250 | |
| line | Member (default) | no | 100 | Hylvaer / Nivaer are titles, see question 5 |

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
    pub status: CrimeStatus,         // Open, later Pardoned / Paid / Served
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
2. The record's weight is `severity × role weight / 100`.

So killing Elyssa Dane, a member of `county-klate` (citizen) and `line-dane`
(member), writes two records: one in Klate, one in the Line of Dane. The Line
of Dane has no parent, so it ends there; Klate's climbs to Floyde and Maphlia.

Ancestors do **not** get records of their own. They feel the crime through
the sum below. That is what stops double counting.

### Effective hostility

Let `grievance(F, X)` be the weight of open crimes recorded by faction `F`
whose offender is charged to faction `X`, plus each child's grievance scaled
by that child's `parent_share`:

```
grievance(F, X) = Σ own open records of F against X
                + Σ over children C of F:  grievance(C, X) × share(C) / 100

effective_hostility(F, X) = clamp(table(F, X) − grievance(F, X), 0, 100)
```

With a 50 % share everywhere, killing a Klate citizen (murder 20 × citizen
100 %) costs **Klate 20, Floyde 10, Maphlia 5**. Killing the Prefect of Klate
(murder 20 × prefect 300 %) costs **Klate 60, Floyde 30, Maphlia 15**. Killing
the Governor of Floyde (a role in Floyde itself) costs Floyde 80 and Maphlia
40, and Klate nothing unless the author wants grievance to flow down too
(question 3).

`World::hostility_toward(from, toward)` returns the effective value. The table
value stays editable as the faction's base disposition, so a dialogue effect
that changes hostility and a crime that lowers it stay separate things. The
friendliness formula in `npc.rs` is unchanged; it reads the effective value
through `standing`.

**Charged to which faction:** the offender's crimes are charged to `player`
when the offender is the player or a follower, otherwise to their primary
faction. That means bandits killing Klate citizens also lowers Klate toward
`bandit`, for free.

Computation: the tree is shallow (at most 3 levels) and the ledger is small,
so the sum is computed on read. If it ever shows in a profile, cache per
(faction, charged-to) and invalidate on `CrimeRecorded`.

## Commands, events, dialogue

| Command | Event | Notes |
|---|---|---|
| `AssignRole { faction, role, person }` | `RoleAssigned` | refuses non-members, and a unique role that is held |
| `RemoveRole { faction, role, person }` | `RoleRemoved` | |
| `SetFactionHead` (kept) | `FactionHeadChanged` (kept) | now assigns the head role |
| `RecordCrime { kind, offender, victim, place }` | `CrimeRecorded` × n | one per recording faction |
| `ResolveCrime { id, status }` | `CrimeResolved` | pardon and so on, for later |

Dialogue conditions: `HasRole { faction, role }`, `IsWithin(faction)`,
`OpenCrimes { faction, cmp }` (counts the subtree, so a Maphlian guard can
know you are wanted in Klate). `IsFactionHead` stays.
Dialogue actions: `AssignRole`, `RemoveRole`, `RecordCrime`, `PardonCrimes { faction }`.

## Loader checks (new `DataError`s)

- A parent that is not a faction; a parent chain that loops.
- A County whose parent is not a Province, a Province whose parent is not a
  Pynumbra (warn rather than refuse, so Other factions can nest freely).
- A role set that does not exist; two roles with one key in a faction.
- A head or default role that is not one of the faction's roles; a head role
  that is not unique.
- A holder who is not a person, not a member, or a second holder of a unique
  role.
- A place whose `county` is not a County faction.

## Editor (Factions mode)

- The list becomes a tree (Pynumbra ▸ province ▸ county), with Lines and
  Other as their own groups, and a filter box.
- The detail pane gains: kind, parent picker, role set, the role table (name,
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
   conditions. Tests on the Klate → Floyde → Maphlia numbers above.
4. Editor: tree list, roles, holders, grievance panel.

## Later (designed for, not built)

- **Witnesses:** a record gets `known_by: Vec<FactionId>` and only counts once
  a faction knows it, which ties into the player-knowledge pattern.
- **Bounties and fines:** a faction's open grievance becomes a price; paying a
  Magistrate resolves records.
- **Decay:** records age out, or never do (question 4).
- **Guards:** holders of an enforcer role turn hostile on sight above a
  grievance threshold.

## Open questions for the author

1. **Which Pynumbri?** The game's regions are the four Pynumbra (Aphlora,
   Maphlia, Shentzlia, Ptormia). The wiki's Umbara index lists eleven
   (Veryll, Verdan, Hale, Kaskaedia, Donnia, Reimhurst, Maphlia, Shentzlia,
   Ptormia, Hylwood, Krysthishi), with Aphlora as the cultural grouping of the
   first six. The draft uses the eleven. Should Aphlora also be a faction
   above its six, or stay a region only?
2. **Is there a top?** Should an Umbara faction (the Grymsol Elohaim at
   Penhyla) sit above all Pynumbri, so crimes anywhere reach the throne at a
   discount?
3. **Down the tree?** Should a crime against Floyde itself (killing its
   Governor) also lower Klate's view of you, and at what share?
4. **How do crimes end?** Never forgotten unless pardoned, paid or served
   (the draft), or do they fade with time?
5. **Hylvaer, Nivaer and the Lines.** Are these roles in a Line, or titles
   that follow from marriage and rank? The draft treats them as titles and
   gives Lines Patron, Heir and Member.
6. **Lines and the tree.** Do any Lines have a parent (a minor Line sworn to
   a greater one, such as Burch holding Korvus under its governor), or are
   Lines always roots?
7. **Followers.** When a follower commits a crime, should it be charged to
   the player's faction (the draft), or only to the follower?
8. **Victim's factions or place?** The draft records a crime with every
   faction the victim belongs to. Should the county where it happened also
   record it, when the victim is a foreigner?
