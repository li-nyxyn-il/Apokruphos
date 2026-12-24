# Room for a camp (T1)

Casimir, 23 Dec: "you need to find a patch of ground with enough space for it,
so if you are on a narrow mountain pass, you wont be able to set up camp until
you find a flat open space large enough for your party".

Spec: Notion, "Companions and the Camp (Design)", under Finding room.

## Steps

1. `camp_ground.rs`: `lay_camp` puts a camp on ground, a pure function of the
   ground, the seed and what the company needs. `plan_camp` runs it where the
   party stands and, with no room, says how many would fit and where there is
   room.
2. `Command::PitchCamp` carries the layout, as `StepOffRoad` carries its
   terrain, so a replay needs no ground. `World.camp` saves it.
   `Command::MakeCamp` stays for where there is no ground to read.
3. `Command::RoughHalt`: no tents, no fire, half the rest.
4. Bevy: the Make camp button plans first. With no room it says why, and the
   Rough halt button shows.

## Rules

- A tent, wagon, animal or fire stands on dry, clear, level ground, off the
  road, with a cell to walk by on every side. Everything can be walked to from
  the first fire.
- One fire for eight people, each with a seat beside it. One tent for two,
  within reach of its fire. One or two people lie in bedrolls.
- Every number is a PLACEHOLDER.

## Not done

Drawing the camp and showing its outline first (T2). Buying tents (T4). The
company stopping by itself at the last good ground before dark (T6).
