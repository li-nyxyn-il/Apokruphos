# The quest journal

Track E of the implementation plan of 21 Dec 2026. Spec:
`docs/superpowers/specs/2026-12-06-quest-system-design.md`, which left a
player-facing quest log for later.

**Done when:** J or a HUD button opens a screen that lists the quests the
player knows of, open ones first, with their dated journal lines, the
current objective and which objectives are done. It scrolls, and works at
360 px wide.

## What changes

New `varif-core/src/journal.rs`: `World::journal() -> Vec<JournalQuest>`.
It only reads `World::quests` and `World::quest_states`.

- An unrevealed quest is left out. Once revealed, it shows the stages it had
  already passed, as the spec's "Unseen quests" asks.
- A hidden objective shows only once done. An objective with no text, and a
  stage with a blank journal line, are passed over.
- A finished quest has no current objective and no objectives.
- Order: open, then finished; within each, the quest that moved last first.

New `varif-bevy/src/render/journal.rs`: the screen, over everything but the
FPS readout and the cursor.

- `HudAction::Journal` and `JournalOpen` in `game/travel.rs`. It opens only
  when the HUD's other buttons would work: not in a conversation or a fight,
  nor while travel plays back. It closes itself if one of those begins.
- While it is open, `input.rs` sends `JournalGesture`s in place of
  `PointerGesture`s, and `hold_the_input` takes the other keys, the wheel and
  the right button before the game's systems run, so nothing moves behind the
  page. F1, F3, F5, F9 and backquote still work.
- The real-time clock waits (`clock.rs`), and mouse look lets the pointer go
  (`look.rs`).

Colours, sizes and scroll speeds are PLACEHOLDER.

## Tests

- `varif-core/tests/journal.rs`: no quests; unrevealed and unstarted quests;
  hidden objectives; dates and blank lines; order.
- `render/journal.rs`: opening and closing; a held J; no quests; the page's
  text; scrolling; input kept from the game; the clock; a conversation.
- `render/hud.rs`: the button shows with the other idle buttons.

The game ships no quests, so the tests bring their own.
