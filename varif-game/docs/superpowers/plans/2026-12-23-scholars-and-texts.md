# Scholars and texts (Track R, step R9)

Design: "Language" in "Levelling (Design)", approved by Casimir on 22 December
2026, and "Language Learning" in the Design Bible. On 23 December Casimir said
of the Apokruphal teachings that the mechanic is wanted now and the writing
comes later. This step reads that as holding for texts too.

**Goal:** texts can be found and read as well as the player knows their
tongue, and the player can become a Scholar, who draws Insights from them.

## What is built

1. `data/texts.ron`: a text's four passes (first English, foreign, word for
   word gloss, scholarly), its tongue, its Insight, and whether it is old or
   comes with its translation. `check-data` checks it, and that the foreign
   pass and its gloss have the same number of words.
2. `library.rs`: reading, studying a text, and what level 7 takes.
3. Level 7 on a sheet: `Character::scholar`, beside the fluent tongues.
4. Commands `StudyText` and `BecomeScholar`. Dialogue actions `FindText` and
   `ScholarTask`, and the condition `HoldsText`, all in the editor.
5. The Pylgrym's page lists the texts, with **Read** and **Study**, and has
   **Master** beside a tongue. The CLI has `texts`, `read`, `study-text` and
   `scholar`. The dev menu finds texts, does tasks and sets level 7.

## Readings

- Words are learned in one fixed order for each tongue, the same in every
  game. Each hundredth learned brings about a hundredth of the words, so a
  short text can show a little more or less than its level's share.
- From level 6 the player reads the first English pass. A translated text can
  be read by anyone, and teaches 3 hundredths once.
- A Scholar's study of a text gives its Insight. If its Beyond has forsaken
  the player nothing comes of it, and the text can be studied again after
  penance.
- The teacher must be near when the player masters the tongue: a companion,
  or someone whose attitude is at least 71, as for the litany.
- Any old text held in the tongue counts. No merchant sells texts.
- The task for Yhlgori is the reversal of the litany, spoken correctly by the
  player at a spirit in a fight or over a haunt in camp, once they are fluent.
  Every other task comes from a talk or a quest.
- Reaching level 7 is not a deed, since the design names only levels 3 and 6.

## PLACEHOLDER

- 8 hours to study a text, 8 hours for the lesson that makes a Scholar (it is
  the day's lesson), and the attitude of 71.
- **Every text.** The three in the data have numbered marks for words and no
  name, and one has an Insight of Khaska with no words. None of it is lore.

## Left for later

- Nobody in the data is a Scholar yet, and no talk or quest gives a text or a
  task, except the reversal for Yhlgori.
- Buying a translated or scholarly pass, which the Design Bible allows.
