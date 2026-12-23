# Roads in the world

Asked for by Casimir on 23 Dec 2026: roads "feel too much like data objects and
not embedded in the world".

**Done when:** a town with several roads can be walked out of without picking
one, and map travel starts from where the party stands.

## What was wrong

- A step out of a gate that several roads share was refused until a road was
  named, and nothing in the 3D view could name one. Every step inside a town
  was refused too.
- Off a road the world knew the party's cell, but the map showed it at the town
  it had left, and Travel was refused.
- Travel pressed on the ground moved the party and then wrote the old place on
  the road back over the new one, so the hours went and the distance did not.

## What changes

- Which road the party is on follows from the cell it stands on. A step onto a
  cell that only another road runs through takes that road
  (`Command::JoinRoad`, in place of `ReturnToRoad`).
- A step inside a town is `Command::StepInTown`. A town is entered and left by
  its gates.
- Camping, resting and waiting work in open country.
- `varif_core::quickest_way` weighs what crossing the country to each point of
  each road costs against how long the roads take from there.
  `travel_toward` walks it.
- On a road, Travel to a place behind turns the party around when that is
  quicker.
- The map marker and the HUD show a party in open country where it is.

## Readings

- Where roads share their cells the party counts as on the first of them in
  `roads.ron` until they part. On the ground the HUD then says only "On the
  road out of Sthepenhall".
- Leaving a road is on foot, as before: a party on horseback or in a caravan
  is refused.
- Near a road (a map cell and a half) the party goes straight, at the pace of
  the ground it starts on. Further off it goes by the macro field.

## Waits on the world map

25 of the 58 roads have no drawn shape (Sthepenhall to Ayin-lil is one). There is
nothing on the ground to walk on, so they work only as orders from the map.

## Tests

`tests/free_travel.rs` in the core, and `game/level/tests.rs` in the Bevy game:
out of Sthepenhall by either road and back, through its streets, into open
country and in again by the gate, onto a road it did not leave, joining a road
part way, turning back, and Travel pressed on the ground.
