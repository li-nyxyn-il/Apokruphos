# The rite of initiation at Yhlgrym

Track P, step P7 of the 21 Dec 2026 implementation plan, and the last of the
track. The design is "Rites and Wards (Design)" in Notion, approved by Casimir
on 21 Dec.

**Done when:** the Pylgrym can stand witness or, once a story betroths them,
swear; staying away blocks nothing; and the quest has an answer for the death
of anyone it needs (Casimir, 22 Dec: anyone but Felydian may be killed).

## What changes

- `data/quests/yhlgrym-initiation.ron`, and three people: the pair at
  Sthepenhall, made with `gen-npcs`, and Hylvannus Ohtys at Yhlgrym.
- `Action::WaitUntil { hour }` and `Action::WoundPlayer(severity)`, in the
  editor's list too. The rite takes the night until morning, and each feast
  takes an evening.
- The pair join by `Recruit`, one conversation each, since an action acts on
  the person being talked to.
- One chain of five nights for both kinds of guest. The flag `pylgrym-sworn`
  decides the ending and whether there is an oath to forswear.

## Deaths

| Who | When | Then |
| --- | --- | --- |
| One of the pair | before the rite | the quest ends; the other can be sent home; a betrothed Pylgrym can still swear |
| The Hylvannus | before the rite | the quest ends, with nobody to hold the rite |
| The Hylvannus | during the feasts | the feasts stop, and the oath or the witness stands |

## Numbers

From the design: +10, +5, a light wound for three days, five nights, one of
them the litany. PLACEHOLDER: the feasts end at 22:00, and two days away ends
them.

## Tests

`crates/varif-core/tests/initiation.rs`, and `sthepenhall_quests.rs`, which
plays every quest every way.
