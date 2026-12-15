# Step 66: Switching levels

Pixel Vista 3D roadmap step 66 (old step 38): **Switching levels** — drop in
from the strategy view into the 3D world (`varif_core::Bubble::drop_in`), walk
on the generated ground (`Bubble::step` / `Bubble::set_out`), pull back out
(`Bubble::pull_out`), `Skip` playback on fast travel, and live game time on
the HUD.

Depends on: step 44 (near terrain), step 65 (strategy view).
Standing rules: D11 (rendering only reads the world; level switching and
walking live in `game::level`, never in `render::view3d`).

Done when: A trip from Sthepenhall to Atzhaim mixing walking and fast travel
gives the CLI's events for the same seed.

## Architecture

- **`game/level.rs` (`LevelPlugin`):**
  - `WorldGround`: holds the shared `Arc<WorldGen>` for the active
    `WorldGeneration` (built lazily when `View::ThreeD` runs or when a
    `LevelAction` is issued, so `View::TwoD` pays zero startup cost, and
    reused by `view3d::ground` so `WorldGen` is built once per world).
  - `ActiveBubble`: `Option<Bubble>`, the live 3×3-chunk core bubble when
    dropped in, or `None` when on the strategy view.
  - `LevelAction` message (`DropIn`, `PullOut`, `SetOut(PlaceId)`,
    `Step(WorldCell)`), processed in `GameSet::Command` right after
    `apply_commands` and before `pump_clock`:
    - `DropIn`: calls `Bubble::drop_in(&game.0, &ground.gen)` without
      mutating `GameWorld`; sets `ActiveBubble(Some(bubble))` and closes
      `MapOpen(false)`. Refuses cleanly via `HudNote` if the party cannot
      drop in (e.g. camped, unshaped road, busy playback, talking/fighting).
    - `PullOut`: calls `bubble.pull_out(&mut game.0, &ground.gen)`, clears
      `ActiveBubble(None)`, and opens `MapOpen(true)` when in `Mode::Place`.
    - `SetOut(PlaceId)` & `Step(WorldCell)`: step the core `Bubble`, emit
      every resulting `Event` as `CoreEvent`, and forward `BubbleError::Refused`
      as `CommandRefused` so `HudNote` reports refusals identically to
      `GameCommand`.
  - Auto-drops in when leaving `Mode::Title` into a `Mode::Place` with a town
    grid in `View::ThreeD`; auto-pulls out if the party camps, starts fast
    travel on the strategy map, or loads a new world (`WorldGeneration` bump).
  - Keyboard controls in `GameSet::Input` (3D view):
    - `Space` skips active playback (`HudAction::Skip`) when no encounter card
      is open.
    - While dropped in (`ActiveBubble` is `Some`), `WASD` / arrow keys step
      the party cell-by-cell along the camera heading via `LevelAction::Step`.

- **Playback, HUD, and 3D view integration:**
  - `game/playback.rs`: while `ActiveBubble` is `Some`, `Event::Traveled`
    emitted by `Bubble::step` syncs `PlaybackQueue.shown` immediately instead
    of creating a 0.3 s strategy-map `Beat::Move` tween, so walking on the
    ground stays continuous and HUD game time ticks live while encounter
    events still open their encounter card. Fast travel from the strategy view
    (`ActiveBubble` is `None`) keeps full `Beat::Move` playback and `Skip`.
  - `game/travel.rs` & `render/hud.rs`: in `View::ThreeD`, `HudAction::ToggleMap`
    switches between strategy view and dropped-in ground (`DropIn` / `PullOut`)
    wherever `can_drop_in` holds (towns with grids AND shaped roads), showing
    `"Drop in"` on the strategy view and `"Map"` when dropped in. `View::TwoD`
    keeps its existing town/map toggle unchanged.
  - `render/view3d/ground.rs`: reuses `WorldGround.gen` when present, and
    follows `ActiveBubble.party` as `ViewFocus` when dropped in (falling back
    to placeholder `walk_the_road` only in standalone `view3d_app` harnesses
    without `ActiveBubble`).
  - `render/view3d/strategy.rs`: `strategy_should_be_active` yields to the
    3D explore camera whenever `ActiveBubble` is `Some` (whether in a town or
    on a road), and HUD displays the live Varif calendar date, clock time,
    level state, and hints.

## Tests

- Drop in from strategy view on a shaped road and in a town, and pull back out
  without changing `GameWorld` when standing still.
- `Skip` jumps fast-travel playback to completion (or up to an encounter card)
  and updates the HUD game time immediately.
- Walking cell-by-cell in `ActiveBubble` advances `GameWorld`, emits
  `CoreEvent`s, updates `ViewFocus` and HUD game time live without triggering
  strategy-map `Beat::Move` tweens.
- **Done when:** Full trip from Sthepenhall to Atzhaim (via Falls and Yhlgrym)
  mixing fast travel (`Travel` + `Skip`), dropping in on roads, walking
  cell-by-cell (`Step` / `SetOut`), pulling back out, and camping/resting
  produces the exact same `Event` stream and final `World` as running the
  same trip directly on `varif_core` (the CLI's engine) for the same seed.
