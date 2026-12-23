# Apokruphal teachings (Track R, step R10)

Asked for by Casimir on 23 December 2026. Design: "Apokruphal teachings" in
"Levelling (Design)" in the Design Bible.

**Goal:** each of the nine Beyonds has room for one unorthodox teaching, with
its own way to rise. It lets a player go round the usual morals of Divine
Favor, at the risk of their name.

## What is built

1. `data/beyonds.ron`: an `apokrupha` for each Beyond, with a name, words, the
   grave acts it embraces and its profane rites.
2. `apokrupha.rs`: finding a teaching, adhering to it, its rites, being seen,
   and renouncing it at the Beyond's krypt.
3. `Favor::standing` gives the standing that counts now, so gifts, dialogue
   and the page follow the teaching by themselves. `Favor::ordinary` is the
   one set aside.
4. Commands `Adhere`, `PerformProfaneRite` and `Renounce`. Dialogue action
   `FindTeaching` and condition `Adheres`, both in the editor.
5. The Pylgrym's page has **Adhere**, **Profane rite** and **Renounce**, and
   says the chance of being seen before a rite. The CLI has `adhere`,
   `profane` and `renounce`, and the dev menu finds teachings.

## Readings

- Adhering is for one Beyond alone, and starts its own standing at Unmarked.
  The ordinary one is kept as it was and comes back on renouncing. The
  teaching remembers how far the player came.
- Nothing offends a Beyond while the player adheres to its teaching, so that
  standing never falls. The risk is to their name.
- Someone Forsaken can adhere, and is then not Forsaken. At Yhlgrym that lets
  them swear and witness again.
- An Insight understood meanwhile counts toward the standing set aside.
- The warning before a grave act still comes, embraced or not.
- "Near" is everyone at the same site, companions and captives aside.
  The rite counts whether or not it is seen.
- Being seen is not a crime, so no guard arrests anyone for it.

## PLACEHOLDER

- 2 hours for a rite, 25 in 100 for each person near, half in the dark, 95 at
  most. The feared tale of size 2, 10 attitude, and 10 hostility from the
  Ecumenci.
- **Every teaching.** Each embraces its Beyond's own grave acts, and has one
  rite that needs the dark and one that needs the krypt. None of it is lore.

## Left for Casimir

- For each Beyond: the name, the words, the acts embraced, the rites, and
  where it is found. No talk or quest leads to one yet, only the dev menu.
- Whether a teaching gives a gift of its own.
- Whether being seen should be a crime.
