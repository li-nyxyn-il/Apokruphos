# The whole-world editor

Asked for by Casimir on 31 December 2026: see the actual world in the editor,
go straight to the chunk to be edited, and use every tool there: terrain,
biome paint, roads, rivers and lakes, and towns built by hand on the ground.
The whole map is drawn at a low detail from far out and a high one from close
by, so that the machine can carry it.

Each part is a pull request of its own.

## 1. The world view

A new editor mode beside World and Terrain. A camera flies over the ground the
game generates (maps, terrain edits, roads and towns), drawn in a panel.

- **Detail.** The ground is a tree of tiles, each 64 x 64 squares: a square is
  one cell (2 m) at level 0 and doubles with each level, so one tile of level
  15 holds the map. A tile splits while its squares are wider on the screen
  than the Detail setting asks, up to a budget of tiles. The count of
  triangles is therefore about the same over the whole map as over one street.
- **Threads.** Tiles are made on other threads from a snapshot of the ground.
  A coarse tile stands until all of its finer ones in view are made. The maps
  and each chunk's edits are shared between snapshots, not copied.
- **At rest.** The camera only draws when the view or the ground changed.
- **Tools.** Terrain mode's brushes, on Terrain mode's session: one undo
  history and one set of files, whichever mode did the work. The brush now
  reaches 48 cells and can move up to 10 m a dab.
- **Finding things.** "Go to" takes a place, a road, a chunk or a cell.

Not the game's own look: no shaders, trees or shadows. It is for finding the
spot and working on it, and has to stay light. `ASSUMPTION`: heights are drawn
up to 6 times over from far out, where true heights would look flat; a
checkbox turns that off.

## 2. Roads by hand

Nodes are planted on the ground. Between one node and the next the editor
finds the most walkable way (slope, ledges, water and what grows there), and
that line is the road. Moving a node finds its two stretches again. The road
is saved with its nodes and its line in world cells.

## 3. Rivers and lakes

Rivers are drawn by nodes, each with a width, and cut their bed into
the ground; a lake is an outline and a level. Both are kept in the world's
data, over the painted maps, and are water to every rule that asks.

## 4. Towns as regions

A town stands on the world's own ground and has no heights of its own. The
heights of the towns there are now move into the terrain edits, so each looks
as it does today. A town is a region of the map: gates, buildings and streets
are placed in the world, and the town's file keeps whatever lies in its
region, by location.

- **The ground.** `StampMode::Ground`: the town adds nothing to the world's
  heights. `towns.ron` holds a copy of them for the town walk, taken again at
  each save. `town-ground` moved the three towns' heights into the edits; every
  height in and round them is the same as before.
- **The tool.** Buildings, streets, walls, ground, gates and sites, the
  region's edges, and founding a town at any place or a new one. Each step is
  one undo.
- **The seed.** The edits fit the seed in `start.ron`. After changing it, look
  at the towns again.

## What does not change

Everything here is a layer over `height.png`, so the sculpting done in Blender
is never written over. Bake, Clear region and Rebase carry work between the
two as before.
