# Step 47: the camera rig

[[apokruphos-documents-hub]]

Pixel Vista roadmap step 47, phase P0 (truth test), from "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec). It depends on step 43 (3D canvas, PR 134) and is based on `main` after step 46 (surface look, PR 139). Casimir said to pick up the next step on 14 Dec. Spec §5.1 (camera rig), §3.2 technique 2 (snap translation, not rotation) and §3.3 (sub-pixel compensation), D5 (Skyrim-style camera) and D18 (third person locked at 60°).

**Done when:** a still camera gives 0 changed pixels in both modes.

## Plan

1. **The rig** (`render/view3d/rig.rs`). `CameraRig` holds the mode (third or first person), yaw, pitch and the wanted orbit distance. `pose` turns it into a camera place and turn for the party's feet:
   - Third person orbits a point 1.6 m up and 0.5 m to the right of the party (the shoulder offset), 4 m out by default, 2.5 to 8 m with the wheel; pitch from −35° to +70°; 60° across (D18).
   - First person stands at a 1.65 m eye with free look, 75° across (PLACEHOLDER).
   - Yaw is a heading clockwise from north; one pitch value means "looking down by" in both modes, so switching keeps the view's direction.
2. **Collision.** The line from the party's head to the wanted camera spot is sampled every 0.25 m against the loaded near chunks; the camera stops at the last sample that stays 0.3 m above the ground. The ground height errs high: the highest of the four cells round the nearest cell corner, which is never below the smooth mesh.
3. **Switching.** V switches; zooming in past 2.5 m goes to first person and zooming out of it comes back at 2.5 m. First person is refused, and left, while the world has a fight.
4. **Turning.** Dragging with the right mouse button turns (PLACEHOLDER for the spec's free mouse-look, which needs a captured cursor).
5. **Snapping.** The camera's position, in its own right and up axes, snaps to the world size of one canvas pixel at the focus distance (the orbit target in third person). The lattice is laid in whole-world metres in `f64`, so moving the floating origin never moves it. The remainder, held to whole screen pixels (½ px steps at ×2, ⅓ at ×3, ¼ at ×4), slides the shown canvas inside its 2 px guard through a new shared `CanvasSubPixel` resource and `CanvasGuard::shifted_rect` in `render/camera.rs`. The 2D view never sets it, so it is unchanged.
6. **Field of view.** `perspective_projection_across` takes the angle across the shown canvas; the rig sets 60° or 75° by mode, and only writes the projection when it changes.
7. **The placeholder camera goes.** `ground::follow_focus` and `CHASE` are replaced by `rig::place_camera`, which runs after the terrain streams and before the canvas slide, in the same frame.

## Guesses (`ASSUMPTION` / PLACEHOLDER)

- Orbit height 1.6 m, start pitch 20°, 0.15° per dragged pixel, 0.5 m per wheel line, 0.3 m ground clearance, 0.25 m collision step and the ±80° first-person pitch are tuning numbers (PLACEHOLDER).
- First person has no orbit target, so its translation snaps at 4 m, the third-person default (PLACEHOLDER).
- Collision is against the ground only. No buildings stand in the 3D view yet; town stamps are part of the ground's heights. Buildings join the collision with the building kit (step 63).
- Canvas picking (`CanvasFit::window_to_canvas`) does not yet add the slide. Picking in 3D is a ray cast from step 52, which should add it.
- The view-model layer for first-person arms comes with the humanoid (step 49); the dialogue two-shot and the tactical camera are later steps (dialogue framing is still an open question, spec §12).
- Rotation is not snapped (spec §3.2); the 0.1° rotation snap stays a P0 option for step 50's capture.

## Tests

`render/view3d/rig.rs` (6): the third-person orbit sits 4 m behind the shoulder and looks along the heading at any yaw and pitch; pitch, zoom and the wheel's switch to and from first person keep to the spec's ranges, and a fight keeps third person; first person is at eye height; rising ground pulls the camera in and keeps it above the ground; snapping lands on the pixel lattice in right and up only, and the canvas slide (whole screen pixels, under half a pixel) puts back what the snap took at ×1 to ×4; moving the floating origin does not move the lattice. `render/camera.rs` (1): the shown canvas slides inside its guard and no further. `render/view3d/mod.rs` (1 new, 1 changed): the done-when check headless, after the slice ground streams in: with no input, the world camera's transform and projection and the canvas sprite are equal and never rewritten over 60 frames, in third person at 60° and first person at 75°; the streaming test now checks the camera stands in the default orbit south of the party.

How the frame looks is checked on screen (`cargo bevy -- --view 3d`): CI is headless. The scripted camera paths and pixel metrics are step 50's capture harness.
