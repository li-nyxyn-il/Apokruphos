# Laying the dead to rest (plan track S, step S6)

From Notion "Death and Capture (Design)", approved by Casimir on 22 Dec 2026.

**Done when:** whoever dies near the party stays where they fell, and can be
laid to rest by their own custom, carried home, searched or left, each with
what follows.

## What changes

- `varif_core::burial` holds the rules: `World.bodies`, `World.marks` and
  `Command::TendDead`.
- A character may worship a Beyond (`Character.worships`). It is empty unless
  the data already says so, and filled for the six people below.
- **The dead** on the bar opens a page of what can be done here. `dead` does
  the same in the command-line game.
- Bodies and marks stand as small props in the 3D view.
- The dev menu's People tab leaves anyone's body where the party is.

| Who worships | Where the data says so |
| --- | --- |
| Demor: Demios | their title |
| Jhasyr: Jhaspyr | their title |
| Hylvannus Ohtys: the Grymsiere | their title |
| Khodryn: Khodos | their title |
| Drakos: Drake | their post, at Drake's krypt |
| Morveth: Phionyx | their post, at Phionyx's krypt |

| Rule (design) | Value |
| --- | --- |
| A grave; a pyre, a tomb or an urn | 2 hours; 4 hours |
| Laid to rest by their custom | companions up 3 |
| At dawn, with a Kraiark | companions up 5, and a tale if they were a foe |
| Brought home | their people less hostile by 5 |
| A companion left where they lay | companions down 10 |
| A body nobody tends | gone after 30 days |

| PLACEHOLDER | Value |
| --- | --- |
| The wrong custom, seen | their people more hostile by 2 |
| What a body and an urn weigh | 80 and 5 |

Every word, shape and colour is PLACEHOLDER too.

## Readings

- A body always shows whom they worshipped, so a player can choose rightly.
- The wrong custom costs only what the right one would have given, and the
  hostility of their people when somebody sees it.
- A tomb takes rock, and a town has none to spare: tombs are for the road.
- Taking a companion's own things offends nobody.
- Nobody mourns a robber the party did not know.
- A body with a story item stays until it is found, and the player keeps the
  item when the body is buried or brought home.
- Being led away as a captive is not leaving someone.
- Bringing a lost companion home settles their people's grievance for them.
- An urn is given to their own people wherever any of them are, or at a krypt
  of Khaska.

## Left for later

- Graves in a town stand where its road comes in, not where someone fell.
- Somebody who dies in open country lies where the party left the road.
- Models for bodies and graves.

## Tests

`tests/burial.rs`: every custom right and wrong, and an unknown one; tombs
and rock; dawn with a Kraiark; carrying, setting down and bringing home;
Donold killed, left and brought back; urns; searching, with its warning; 30
days, and a story item kept; passing a grave; captives not blamed; saves.
The page is tested in `render/captivity.rs`, the props in `view3d`.
