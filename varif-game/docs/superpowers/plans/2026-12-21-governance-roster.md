# The governors and magistrates of 192 zdy

Track F, step F1 of the 21 Dec 2026 implementation plan. The Khronologies
tome (Notion, Volumes IV-A and IV-B) names who holds each office of the
Umbara in 192 zdy. PR #157 added the people of Volumes I to III; this adds
the rest.

**Done when:** every Pynumbra, province and county has its head, every
county has a magistrate, all ten Maphlian senate seats are filled, and
`check-data --strict` is clean.

## What changes

- `data/people/`: one file for each of the 145 office holders with a stat
  block in Volume IV and no file yet. Age, heritage, akstada, level and body
  stats are the tome's.
- `data/factions.ron`: every office in Volume IV, including those of people
  from Volumes I to III, who also gain the membership the office needs.
- Roles: `right-hand` moves into the `pynumbra` role set, since nine
  Pynumbri now have one. `umbara` gains an Umbral Legate and an Imperial
  Treasurer. The provinces with no named counties, and Krysthishi, gain a
  magistrate.

## Readings (PLACEHOLDER)

- The tome gives no tongue or attitude: each speaks the tongue of their
  heritage (Ecumenci clergy also Yhlgori), at attitude 50.
- Low Lines get no faction of their own. Their members' primary faction is
  the office they hold.
- Seats the map lacks use the nearest seat it has, as PR #157 did.

## Tests

`crates/varif-core/tests/governance.rs`: no seat is vacant, no unique role
has two holders, offices go to the people the tome names, and no two people
share a full name.
