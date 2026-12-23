# Divine Favor (Track R, step R7)

Design: "Levelling (Design)" in the Design Bible, approved 22 Dec 2026.

**Goal:** the player stands somewhere with each of the nine Beyonds, by what
they come to understand and what they do, and never finds out who is
listening.

## What is built

1. `data/beyonds.ron`: the nine, what each is of, the gift, the grave acts
   with their warnings, and the Insights.
2. `favor.rs`: a standing for each Beyond, from Forsaken (-1) to Chosen (3).
   Half a gift comes at Noticed (1) and the whole at Favoured (2).
3. `Action::Insight(key)` raises a standing by 1, once for each Insight. Three
   are placed: Yhlgrym's feast nights (P7), and two Sthepenhall quests.
4. `Action::GraveAct(key)` on a dialogue choice lowers one. The talk stops
   first at a node made on the spot (`<doubt>`): a companion's warning, or the
   player's own thought when alone, and the choice to go on or not. Killing a
   foe who yielded is the one act the rules see for themselves, and it has to
   be chosen twice.
5. `Command::DoPenance`: 8 hours at the Beyond's krypt, once for each offence,
   and the player stands at 0 again.
6. The gifts, each in the rule it belongs to: healing, a night's rest, strain
   on rough ground and by daylight, study, the first round's aim, the drain of
   spirits, the noticing of stalkers, and the morale of foes.
7. Condition `Favor(beyond, at_least)`, in the dialogue editor with the two
   actions. The loader refuses a grave act that is not on a choice, has no
   warning or is not known.
8. "Do penance" and "Something is stalking you" in the HUD, the warning in
   talks and fights, the CLI's `favor` and `penance`, and the nine standings in
   the dev menu.

## Readings

- An Insight that comes while the player is Forsaken by that Beyond does
  nothing, and is not used up.
- Each act done while already Forsaken adds a penance. The standing comes back
  with the last.
- Ordinary Insights stop at Favoured. Only those marked `chosen`, for the
  story, reach Chosen. None is marked yet.
- The gifts are the player's own, not the party's.
- "High and rough ground" is rough terrain, and Jhaspyr's gift covers all
  travel by daylight.
- Demios shakes people and beasts, not spirits, and nothing offends Demios.
- A Pylgrym forsaken by Grymsiere cannot swear or witness at Yhlgrym until the
  penance is done. The Hylvannus says so, in invented words.
- Any one of the four feast nights whose teaching is not written yet brings
  the Insight of the feasts. The third night teaches the litany instead.

## PLACEHOLDER numbers and words

Every gift's amount, the 8 hours of penance, the 12 cells at which a stalker
is noticed without any gift, and the words of every warning.

## Left for later

- Every Insight's text is blank and waits for Casimir (R9).
- There are no truces, sleepers, oaths, bondage or graves to rob in the rules
  yet, so those acts wait on dialogue that names them. No shipped quest does.
- The page that shows the nine standings is R8.
