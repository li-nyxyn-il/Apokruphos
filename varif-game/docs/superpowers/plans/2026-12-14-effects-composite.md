# Step 48: effects and composite

[[apokruphos-documents-hub]]

This is Pixel Vista roadmap step 48, in phase P0 (truth test), from "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec).

- **Depends on:** step 46 (surface look, PR 139).
- **Based on:** `main` after step 47 (camera rig, PR 140).
- **Started:** Casimir said yes to it on 14 Dec.
- **Spec:**
  - §1.2 steps 3 and 4 (the EFFECTS pass, then the composite);
  - §3.1 (effects are not quantised but are ramp-bound);
  - §4.2 (sky, haze);
  - D12 (effects may leave the palette);
  - D13 (2 × 2 dome dither, haze never dithered);
  - D19 (effect colours only from palette ramps).

**Done when:** the effect hue check passes, and surfaces stay 100% in palette.

## Plan

1. **One shader, two passes** (`render/view3d/effects.wesl`, `effects.rs`). Both run in `Core3dSystems::PostProcess`, after the surface LUT + outline pass (now in its own `SurfacePostSet`) and before tonemapping.
   - The **EFFECTS pass** draws the `Rgba16Float` EFFECTS target, premultiplied and HDR.
   - The **composite** reads the surface result, the ID and depth buffers and EFFECTS, and writes the canvas.
2. **Sky dome** (where ID is 0). The mode's sky ramp ("Day sky blue" by day) runs from the horizon (lightest) to 60° up (darkest). It is cut into 4 bands a ramp step, and a 2 × 2 ordered dither on dome cells (one canvas pixel of angle each) picks between neighbouring bands. The dither is anchored to the dome, so it never swims when the camera turns. The sun is a 0.6° disc in "Highlight Gold" with an 8° glow toward "Star Gold", posterised.
3. **Haze.** Four undithered distance bands on surfaces at 8, 25, 80 and 200 km (spec's clear-weather numbers, PLACEHOLDER). Each band takes a step further along "Atmospheric haze / distance", leaning toward the sun colour when looking into the sun.
4. **One fog.** A fog bank is a box lying on the ground, thinning to nothing at its top. It is marched in 8 samples along the ray and cut off at the surface depth, so the ground in front hides it. Its colour is the haze ramp's lightest step leaning toward the sun colour.
5. **One fire.** A flame is an ellipsoid marched in 8 samples, hot low and at the core.
   - Its flicker noise is on a 10-a-metre grid anchored to the fire, stepped at 12 fps.
   - It is coloured along "Torchlight", up to 3× bright (HDR) at the core.
6. **Ramp-bound colours (D19).** Every effect colour is a ramp row and a 0 to 1 position, looked up in the existing ramp table texture and blended between two adjacent steps. No effect takes a free RGB colour.
   - HDR colours are brought back into range by their largest channel, never clamped channel by channel, so a blend can't make a hue its endpoints lack.
   - The sun colour is "Gold / bronze" (PLACEHOLDER for the region's sun colour, step 59).
7. **Bloom from effects only.** Only the HDR part of an EFFECTS texel (the colour scaled by how far its brightest channel is over 1) blooms, through a 12-tap kernel out to 4 px. Surfaces and fog never bloom.
8. **Effect alpha is posterised to 6 steps** (spec §1.2, Proposed), so fog and glow keep a pixel feel.
9. **Placement.**
   - `EffectsScene` (PLACEHOLDER) sets a campfire 6 m east and 8 m north of where the view starts, and a 40 × 40 m, 4 m deep fog bank 48 m north of it.
   - `EffectsFrame` places them on the loaded ground from the floating origin every frame, with the sun and the flicker step, and is extracted to the render world.

## Guesses (`ASSUMPTION` / PLACEHOLDER)

- The tuning numbers (sky top 60°, sun disc and glow sizes, haze amounts, fog density, fire size, density and glow, bloom weights) are PLACEHOLDERs.
- The sun colour and the sky ramp follow `SurfaceLighting` (Day for now). Real per-region sun colour, palette modes and the sun's place come with steps 58 and 59.
- The sun's glow is only drawn on sky pixels. Glow spilling over a ridge in front of the sun is not drawn.
- The dawn/dusk veil, stars, clouds and magic wait for steps 59 and 60. Rain and snow wait for weather.
- The hue check reads "no stray hue" as: a pixel an effect touched keeps its OKLab hue within the smallest arc of the hues it was blended from, give or take 10° (PLACEHOLDER). Those hues are its surface colour and the colours of the ramps that touched it. Greys (chroma under 0.03) pass.
- On screen, the effects can only be checked on a machine with a GPU. CI checks the shader with naga and runs the CPU mirror.

## Tests

`render/view3d/effects.rs` (8):

- **Done-when check:** a CPU frame with sky, sun, a fire and a fog bank over grass, with near ground and with the ground pushed 10 km out into the haze. Every covered pixel passes the hue check, and every pixel no effect touched is its surface's exact palette colour.
- **The check catches a stray hue:** a green pixel in the fire fails.
- **Effect colours are ramp blends:** every effect colour lies on the segment between two adjacent ramp steps, and the ramp ends are exact palette colours.
- **Sky:** a dome direction has the same colour whichever way the camera turns, and the sky only takes its band colours.
- **Haze:** it comes in bands, only past 8 km.
- **Bloom and depth testing:** only the fire is HDR and blooms, and ground nearer than the fog hides it.
- **Hue arcs:** they wrap round.
- **Shader:** `effects.wesl` compiles through Bevy's WESL cache with both entry points, and naga validates the module.

The step 46 SURFACE capture test and the 3D view's earlier tests pass unchanged.
