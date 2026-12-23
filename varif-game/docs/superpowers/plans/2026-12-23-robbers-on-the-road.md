# Robbers on the road (plan track S, step S5)

From Notion "Death and Capture (Design)", approved by Casimir on 22 Dec 2026.

**Done when:** a road day can bring robbers in place of animals, who ask for
payment before they strike, and a road whose robbers were beaten is quiet for
100 days.

## What changes

- `data/encounters/robbers.ron` holds the numbers and names, and
  `varif_core::robbers` the rules.
- A road's `encounter_chance` still says whether something turns up on a day.
  Of those days a share is robbers, so they and animals can never come on the
  same step.
- They stop the party (`World.holdup`) and wait for an answer
  (`Command::AnswerRobbers`): pay what they ask, let them take everything they
  want, or fight. Until then every other command is refused, as at a gate.
  The same page asks in both views, and the command-line game numbers the
  choices.
- A lost fight goes by the bandits' own defeat table: usually robbed,
  sometimes held or left.
- Robbers are people, in the bandits' faction. Each road has its own band
  (`World.bands`). They are found in no town (`Person.out_of_sight`).
- The dev menu's Combat tab has robbers stop the party on a road.

| Rule | Value |
| --- | --- |
| A band | 2 to 4 (plan) |
| Quiet after they were beaten | 100 days (plan) |

| PLACEHOLDER | Value |
| --- | --- |
| Share of a road's encounters | 15 in 100 |
| After dark, 20 to 5 | twice as many |
| Between two regions | twice as many |
| What they ask | a quarter of the party's coins, and at least 100 copper while it has them |
| Quiet after they got something | 10 days |
| Levels, ages | 1 to 3, 18 to 45 |
| Names | given names from the generator's stock |

Every word is PLACEHOLDER too.

**How often:** over 3000 days on the three roads of the slice, met at every
hour in turn, 136 (4.5%) brought robbers and 406 (13.5%) animals.

## Readings

- "Near borders" is a road whose two ends lie in different regions. On the
  slice that is the Falls to Yhlgrym.
- Robbers keep to the roads. They leave a caravan alone, and a player who has
  joined the bandits.
- An empty purse can always give in, so nobody is made to fight.
- A band that got away with something has it when it is next met. After 100
  days those who lived come back, with others in place of the dead.
- Someone who runs from them has not beaten them: 10 days, not 100.

## Left for later

- Capturing a robber still does nothing (S7).
- Robbers who may kill (S9).
- What robbers say in a talk.

## Tests

`tests/robbers.rs`: robbers and animals never on one step, and the share
above; payment before a blow; an empty purse; beaten robbers stay away 100
days; a lost fight goes by the bandits' table; night and borders; a save made
while held up; the same day brings the same band.
