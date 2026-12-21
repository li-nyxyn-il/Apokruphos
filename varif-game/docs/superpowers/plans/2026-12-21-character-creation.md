# Character creation in the 3D game

Step L1 of the implementation plan of 21 Dec 2026, and item 24 of the
refactor plan of 12 Dec (`Command::ConfigurePlayer`). Casimir agreed on
21 Dec to build it early with the capsule stand-in, and that the Pylgrym
keeps the sample pack.

**Done when:** a new game opens on a screen that chooses the player's name,
age, blood, heritage, Akstada, tongues, background and factions, in both
views and at 360 px wide; a blank name or invalid sheet is refused and
changes nothing; a replay rebuilds the same Pylgrym.

## The rule (`varif-core/src/command/creation.rs`)

- `Command::ConfigurePlayer(PlayerSetup)` holds only what can be chosen, so
  it cannot touch the pack or the stats. It checks the name, the factions and
  `Character::check`, then raises `Event::PlayerConfigured`.
- `World::journey_started` turns true with the first accepted command or the
  first movement of the clock, and the command is refused after that. A save
  from before the field loads as started.
- A faction must be open to the player (`joinable`, in play) or already on
  the player's sheet in the data. The egui window let any faction be picked
  and marked the closed ones "(not open)"; there are about 190 now.

## The screen (`varif-bevy/src/render/creation.rs`)

- `TitleScreen::{Front, Create}` is a sub-state of `Mode::Title`, so all that
  waits for the title to end (the HUD, the clock, saving) still does.
- One row a choice; tapping a row opens its list. The name and background are
  typed. On the web a touch asks for them in the browser's own prompt, since
  a phone shows no keyboard for a canvas.
- The stand-in is the party model's capsule and facing block, drawn by a
  camera of its own into a small picture, so it shows in the 2D view too and
  shares nothing with the 3D view's materials. `spawn_stand_in` is what the
  person model will replace.

PLACEHOLDER: colours, sizes, the stand-in's light and camera, 40 characters
for a name and 240 for a background.

## Tests

- `varif-core/tests/creation.rs`: the choices land and the pack stays; each
  refusal changes nothing; refused once started; the replay; an old save.
- `render/creation.rs`: a character made in each view; a refusal shown and put
  right; factions; Enter and Esc; typing; lists; taps and drags.
- 360 px wide is checked by screenshot, as no UI layout runs in the tests.

L2, retiring the egui window, follows in its own PR.
