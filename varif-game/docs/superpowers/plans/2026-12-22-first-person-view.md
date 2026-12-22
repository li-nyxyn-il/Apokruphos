# First-person view

Track M of the implementation plan of 21 Dec 2026 (Notion), from calls 32 and
33 that Casimir answered yes that day. Spec: 3D Pixel-Vista Engine Spec,
section 5.1.

**Done when:** the player can set how wide the first-person view is, from 70°
to 90°, and it is kept between sessions. Talking in first person stays in
first person, frames the speaker, and gives the view back exactly.

## What changes

New `varif-bevy/src/settings.rs`:

- `Settings` holds the first-person width, 75° to start and held to 70° to
  90°. `SettingsPlugin` reads `settings.ron` as the game starts and writes it
  on each change. A missing or broken file gives the defaults.

`render/hud.rs`: "Narrower view" and "Wider view (75 deg)", shown only while the
party walks the ground in first person. Each press is 5°.

New `render/view3d/talk.rs`:

- `TalkFrame` lies over `CameraRig` and never changes it. In a first-person
  talk the view turns to the speaker's eyes and narrows by 10°, over 0.6
  seconds, and eases back when the talk ends.
- The speaker's place comes from `Bubble::people`. A companion has none, so
  the view narrows without turning.
- `Looking` is what the camera, the sky dome and the compass now read.

`render/view3d/rig.rs`: while someone is talking, V and the wheel do not
switch between first and third person, and a first-person view does not turn
with the mouse. `FIRST_PERSON_FOV_DEGREES` is gone. Third person stays at 60°.

## Differences from the plan

- The framing is in a file of its own rather than in `rig.rs`, which is long.
- The 3D view draws no townspeople yet, and a talk there can only be started
  from the dev menu. The camera turns to where the speaker stands.
- The browser build has no files and no 3D view, so it keeps no settings.

## Placeholders

The 10° narrowing, the 0.6 seconds, the 5° a press, the half metre inside
which a speaker is not turned to, and the file's place beside `save.ron`.

## Tests

The width is held to its range, from the buttons and from a file; the next
session keeps it; a broken file gives the defaults. The buttons show in first
person only. A talk faces the speaker the short way round, holds still, and
leaves the camera exactly as it was, also when left half way. Third person
never changes.
