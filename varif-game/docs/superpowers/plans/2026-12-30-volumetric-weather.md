# Volumetric fog, clouds and rain

Casimir, 30 Dec 2026: volumetric weather, clouds and fog, with the volumes
"beneath the pixel filter which then beneath the shading so that we have real
volume physics". "I want to watch fog rolling down hills and clouds swirling
across mountains summits", because now "it just looks kind of flat and boring".

## The order of the layers

From the bottom up, as asked:

1. **The air** (`view3d/volumes/air.rs`): its physics, over the real ground.
2. **The volume** (`view3d/volumes.wesl`): marched through once for every four
   pixels of the canvas, and stopped by the ground. It keeps the shape alone:
   how much air, how much light reaches it, how far off. No colour.
3. **The pixels**: the composite lays that on the 640 × 360 canvas. A near edge
   takes nothing from the air that was seen past it.
4. **The shading**: on those pixels, light in five tones with soft edges, in the
   colours of the hour. Then the fires, the bloom and the tone curve, as before.

So the physics is smooth, and the picture is still in pixels. Nothing in it is
dithered or jittered from frame to frame, which would flicker.

## The air

Three square grids go along with the party, of 128 × 128 cells each: 32 m, 256 m
and 2 km a cell, out to 2, 16 and 131 km.

- **Fog** is a shallow layer of heavy air. Each cell has a depth, each side
  between two cells a speed. It runs down the slope of its own top, so it leaves
  the ridges, pours down the hollows and pools. It forms in patches and thins
  everywhere, so there is always more on its way down.
- **Wind** is a flat fluid with the summits in its way: it parts round them and
  turns in eddies behind. Where it climbs, high up, it leaves cloud. That goes
  partly with this wind and partly with the weather's own, over the top, so it
  trails off the summit and into the eddies.
- The wider grids' time runs faster (8 and 64 times). A cloud 50 km off that
  moved at its true speed would seem painted on.
- It runs on another thread, 12 times a second. In a capture it is waited for,
  so every machine draws the same.
- It reads the ground and the weather and writes nothing (D4).

## The clouds

- How much of the sky is covered, and where, is as it was: `cloud_noise`, by the
  seed, the place and the weather's epoch. The clouds stand on that cover and
  the ground's shadows are cast by it, so the cloud over the sun is the one that
  shades.
- Their foot is a height above the lowlands, not above whatever ground is under
  them. Mountains stand up through them.
- They go on moving while the clock stands still, at five times the wind.
- Rain and snow hang under the thick of them in leaning curtains. The drops
  close by are the ones there were (`rainfall`).

| Sky | Clouds | Foot | Height |
| --- | --- | --- | --- |
| Clear | on the summits only | 1,500 m | |
| Haze | heaped, with gaps | 1,500 m | 1,300 m |
| Overcast | a closed deck | 1,300 m | 900 m |
| Rain | closed, with rain under it | 900 m | 1,400 m |
| Storm | closed, dark and towering | 800 m | 4,500 m |
| Snow | closed, with snow under it | 900 m | 900 m |
| Fog | fog on the ground, 24 m deep on the flat | | |

All these numbers are PLACEHOLDERs.

## Measured

On a software renderer, 1280 × 720, at the foot of the mountains looking east,
in third person. Before is main without this. Shimmer is the worst frame's.

| Sky | Frame before | Frame after | Flicker, turning, before | after |
| --- | --- | --- | --- | --- |
| Haze | 322 ms | 371 ms | 6.55 % | 6.95 % |
| Fog | 353 ms | 374 ms | 4.76 % | 2.96 % |
| Rain | 339 ms | 367 ms | 6.31 % | 6.24 % |

Standing still, at most 0.01 % of the picture flickers in all three. The volumes
cost more the more sky is in view, which these paths have little of. Not
measured on a real graphics card.

## Readings to confirm

- Clear weather has cloud on the high mountains. It had no cloud at all.
- Fog lies on the ground in foggy weather only, as before. Wraiths still go by
  the weather, which this does not touch.
- In fog the haze over far land begins farther off than the spec's 0.3/1/3/8 km
  (now 1/4/15/50 km), so that what stands over the fog is seen. The fog hides
  what is in it by itself.
- A closed sky is lit from under: its billows hang down dark, and the light
  comes through where it is thin.
- Drops close by are drawn one by one, so the rain in the air begins 600 m off.
- Cloud thins to nothing within 250 m of the eye, so that a party on a mountain
  is never blinded by it.
