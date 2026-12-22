# Language levels (Track R, step R2)

Design: "Levelling (Design)" in the Design Bible, approved 22 Dec 2026.
Waits on R1 (merged) and, for the tongue deed, R4.

**Goal:** a sheet says how well each tongue is held, from 0 to 7, and the
player can get better at one. Nothing in conversation asks yet: that is R3.

## What is built

1. `tongues.rs`: the eight levels, the hundredths each takes, the link
   between Aphlian and Maphlian, `Character::tongue_level`, `World::lessons`.
2. `Character.tongues` stays the list of tongues held in full (level 6).
   Beside it `Character.learning` holds those part way, in hundredths. So old
   saves, people files and the generator read exactly as before, and a listed
   tongue is at 6 with no conversion.
3. `Command::Study { tongue }`: an evening in camp or a day at a nedia. The
   first talk of the day teaches from `World::interact`.
4. `Deed::Tongue`: level 3 and level 6 of each tongue.
5. Rites: 3 points a level of Yhlgori, 20 at 6. A saved fight that says only
   whether a speaker has Yhlgori reads as 6 or 0.
6. A "Study" button for each tongue taught here, the CLI's `study`, levels in
   the sheet editor, the tongues a nedia teaches in the world editor, and
   `DebugCommand::SetTongue` in the dev menu.

## Readings

- Only the player studies. A companion's tongues change by data or dev menu.
- One lesson a day in all, whatever the tongue, at any hour.
- "Too tired" is less than half of fatigue left. A day at a nedia does not ask.
- A talk is in the first tongue on the speaker's sheet that the player is not
  fluent in, so someone with three tongues teaches one a day, not three.
- A level that a linked tongue already gave is no deed when study passes it.
- A nedia in ruins teaches nobody.
- The creation screen still picks tongues held in full.

## PLACEHOLDER numbers

Evening 2, nedia 5, talk 1 hundredths; an evening is 2 hours and a day at a
nedia 8; tired below 50 fatigue; the link gives half, at most 3; Yhlgrym's
nedia teaches Yhlgori and Shentz, Drazihaim's Yhlgori and Aphlian. The other
nedias teach no tongue yet.

## Left for later

Level 7 and texts (R9), what a level opens in conversation (R3), and the page
that shows it all (R8).
