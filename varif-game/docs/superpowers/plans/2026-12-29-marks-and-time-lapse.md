# Marking places, going anywhere, and watching the way

Casimir, 29 Dec 2026:

- "if you're looking at the map, you should be able to click on a point and mark
  it as a new location and then you can travel there", road or no road.
- From the world: "press a button and then click on some point in the distance
  and it'll make that point a location on the map that you can travel to".
- Quests, quest givers, followers, other people and items can mark places too.
- "those locations should be temporary markers that you can remove".
- "a mode where you can view the travel but not be in the map", quick, "like
  it's a time lapse".

## Rules (`varif-core`)

- **A mark** is `MapMark` (`marks.rs`): a key, a name and a spot, a world cell or
  a point of the map. Marks are part of what the Pylgrym knows
  (`PlayerKnowledge::marks`), so they are saved and anything that can reveal
  knowledge can make one: `Reveal(Mark(...))` in a quest stage, a dialogue
  answer, an item or a follower's talk, and `Command::Reveal` for the player.
- **Rubbing out** is `Command::Unmark` for the player and `Unmark("key")` for
  data. Any mark can go, whoever made it.
- **No quest waits on a mark.** `ReachedSpot(at: ..., cells: ...)` fires on the
  spot itself, so rubbing the mark out breaks nothing.
- **Across country** (`across.rs`). `way_across` finds the way on foot over the
  coarse ground, round water and cliffs, to a point or as near as anyone can
  stand. `travel_across` walks it for up to one order (8 hours).

## The view (`varif-bevy`)

- **The pin** (`game/marks.rs`). A tap on empty map pins the point. The party
  can travel there and nothing is left on the map after. **Mark it** keeps it as
  a mark, **Rub it out** removes one.
- **By sight** (`view3d/sighting.rs`). X, or **Mark a place**, gives the mouse
  its cursor. The click is followed along the line of sight to the first ground
  it meets, near chunks first, then the far levels with the planet's curve.
- **The way watched** (`view3d/time_lapse.rs`). The playback queue is the same
  one the map plays. While it is watched it runs slower, sets off and stops
  gently, and the view is carried over the country, with the clock and the sun
  following it.
- **The ground on the way** (`view3d/far`). The view covers a kilometre or more a
  second, so no near ground can be built under it. The far levels are drawn
  without the hole for the near ground, in whole sets built out of sight and
  shown at once. The near ground is built at the end of the way meanwhile.

## Choices made

- Off the road the party goes on foot, whatever it rides.
- Dusk does not stop a way across country, as it does a road.
- A peak too steep to stand on, or a point in the sea, is gone to as near as can
  be.
- The ground on the way is bare, as far ground is: no trees.
- With the map in hand, **Travel** plays on the map as before and **Watch the
  way** plays in the world. M goes over from one to the other on the way.

## PLACEHOLDER

Marks' names ("3 leagues northeast of Sthepenhall"), the cross that draws them,
all button words, and the time lapse's length, height and speed.

## Later

- Letting the player name a mark.
- Marks on the 2D view's map.
