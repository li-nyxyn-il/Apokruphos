# Sex on the character sheet

Track K, step K3 of the 21 Dec 2026 implementation plan (NPC-06, decided by
Casimir on 21 Dec 2026).

**Done when:** a character can have a sex, generated people do, the editor can
set it, and every older save and people file still loads.

## What changes

- `varif-core`: `Sex` (Female, Male) moves here from `varif-gen`, and
  `Character.sex` is an `Option<Sex>`. Left out of a file it reads as none, and
  none is not written, so existing files and saves keep their text.
- `varif-gen`: the drawn sex goes on the sheet instead of in a comment.
- Editor: a Sex choice on the Sheet tab, with "not set" for people whose sex
  nobody has given.
- CLI: `sheet` shows it when it is set.

Nothing guesses it for people written by hand, and no rule reads it.

## Left for later

A farewell line for every generated person needs `Bucket::Farewell` (step K1).

## Tests

- `varif-core`: a person file without the field loads as none and is written
  back without it; one with it keeps it.
- `varif-gen`: everyone in a batch has a sex that fits how they are addressed,
  and pinning another trait doesn't change it.
