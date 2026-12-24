# The camp in the world (T2)

Casimir, 23 Dec: "I want the camp to be set up in the game world, not as a
separate cell."

Spec: Notion, "Companions and the Camp (Design)", under The camp grows, Finding
room and An evening.

## Steps

1. Core, `camp_seats.rs`: `World::camp_seats` gives everyone a place by a fire,
   those who think best of the player nearest them. `Bubble` lets a camped
   party walk about its own camp: no time passes for the world, nothing solid
   is walked through, and it may not leave.
2. Bevy, `game/level`: a camped party stays on the ground, and M goes to the
   map and back as at any other time. Pitching puts the player at their seat,
   packing up puts them back where the party left the road.
3. Bevy, `game/camp_plan.rs`: on the ground, Make camp shows the outline first
   and asks. Walking shifts it. Pitch here, or Not here.
4. Bevy, `view3d/camp.rs`: tents, bedrolls, wagons, animals, fires and seats as
   stand-in shapes, and the outline. `townsfolk.rs` seats the company.
5. `local_lights.rs`: one light for each fire, the nearest `MAX_CAMPFIRES`; the
   embers of the rest glow by themselves.
6. Look at it by day and by night, for a company of 9 and of 50, and time a
   camp of 50 against the same ground without one.

## Not done

Choosing who sits where, and quarrels over fires (T10). Walking away from a
standing camp (T6). Buying the tents (T4).
