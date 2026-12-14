# Step 46: the surface look

[[apokruphos-documents-hub]]

Pixel Vista roadmap step 46, phase P0 (truth test), from "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec). It depends on step 42 (palette in Rust, PR 133) and step 44 (near terrain, PR 135). Spec §1.2, §2.2, §3.1, §3.2 and §3.4: index-space banded lighting on a custom surface material, world-anchored texels so a texel keeps one colour regardless of the camera, an ID buffer (`R16Uint`, 0 = sky) and `DepthPrepass`, and the outline + OKLab surface LUT pass on `ID != 0` so SURFACE is 100% in palette before any effects touch it.

**Done when:** a SURFACE capture is 100% in palette under `palette_check.py --strict-mode`.

## Plan

1. **Depth prepass on the 3D camera** (`render::camera`). `WorldCameraKind::Perspective` spawns with `DepthPrepass`, giving the post pass a readable depth buffer (`ViewPrepassTextures::depth_only_view`).
2. **GPU palette textures** (`view3d::surface`). Built once from `Palette::bundled()` (step 42): the 5 × 34 `Rgba8UnormSrgb` ramp texture (`RampTable::texture`), a 256 × 1 `Rgba8UnormSrgb` swatch table, a 256 × 1 `R8Uint` two-steps-darker outline lookup (`Palette::shift(i, -2)`), and one 512 × 512 `R8Uint` 64³ OKLab LUT (`PaletteLut::texture`) per `LightMode`.
3. **Index-space banded lighting and world-anchored texels** (`view3d::surface`, `surface.wesl`). Replaces the placeholder CPU sun bands and unlit `StandardMaterial` on near and far terrain. Each terrain face carries its unshaded base swatch (packed as ramp and base step), its surface material ID (`1..=255` for ground, cliff, road, bridge, stairs, stamp, wall, water, skirt; `256+` reserved for objects via `SurfaceObjectId`), and surface flags. The fragment shader snaps `world_position` to world-anchored texels shifted by `GroundOrigin` so floating-origin rebases never move the pattern, picks a light band from `N·L` (3 lit bands plus a shadow band) against the placeholder sun direction (until step 58), adds deterministic world-space ground noise on biome tops, and reads the exact palette swatch from the ramp texture.
4. **ID pass** (`view3d::id_pass`, `surface_id.wesl`). A `Core3d` pass after `MainPass` and before `PostProcess` clears `PixelVistaTargets.id` (`R16Uint`) to 0 and draws every `SurfaceMaterial` mesh against `ViewDepthStencilTexture` (`CompareFunction::GreaterEqual`, depth writes off), writing the object or per-vertex material ID.
5. **Outline + surface LUT pass** (`view3d::post`, `surface_post.wesl`). A `Core3d` post-process pass in `Core3dSystems::PostProcess` before `tonemapping`. Where `ID == 0` (sky), it skips quantisation and outlines and writes transparent `Void Ink`. Where `ID != 0`, it quantises the surface pixel through the active `LightMode`'s 64³ OKLab LUT, then checks the four neighbours for ID edges (against sky, a farther surface, or a coplanar material border using a higher-ID tie-breaker so the border stays 1 px) and depth edges (linear depth jump > 3% of distance, PLACEHOLDER). Outlines sit 1 px on the inner side of the nearer surface: 2 ramp steps darker under 200 m, `"Atmospheric haze / distance"` steps between 200 m and 5 km, and none past 5 km. Every surface and outline pixel reads its final colour from the swatch table.

## Guesses (`ASSUMPTION`)

- Smooth biome ground shares one material ID (`SURFACE_ID_GROUND`) so rolling hills do not draw 1 px grid lines along cell-aligned biome borders; ridges still outline on depth edges, and cliffs, roads, bridges, stairs, stamps, walls and water each carry their own ID.
- World-anchored terrain texel density is 4 texels/m (0.25 m, dividing `CHUNK_METRES = 64 m` evenly) with a two-octave integer hash for subtle ground variation; tuned at P0 (step 50).
- The sun direction and 4-band thresholds (`0.82`, `0.45`, `0.12`) are placeholders until step 58's core `sun_at`.
- Depth-edge hysteresis and palette-index hysteresis are left off by default per spec §3.2 and §11.1 (P0 options only if the shimmer test calls for them).
- On screen, the GPU passes run on Casimir's machine; CI verifies shader compilation through Bevy's WESL `ShaderCache`, headless Bevy setup, CPU-reference parity with the shaders, and runs `palette_check.py check --strict-mode` on rendered SURFACE PNG captures for every `LightMode`.

## Tests

`view3d/surface.rs`: index-space lighting produces four bands and stays on the swatch's ramp; world-anchored texels are invariant to camera position and floating-origin chunk shifts; GPU palette textures match `Palette`, `RampTable` and `PaletteLut` for all four `LightMode`s; `surface.wesl`, `surface_id.wesl` and `surface_post.wesl` parse and resolve through Bevy's WESL `ShaderCache`. `view3d/post.rs`: ID and depth outlines sit 1 px on the inner side of the nearer surface, use 2 steps darker under 200 m, haze steps between 200 m and 5 km, and none past 5 km; sky (`ID == 0`) is skipped; a rendered SURFACE capture of slice terrain passes `palette_check.py check --strict-mode` with 100% of surface pixels in palette for Day, Golden, Overcast and Night. `view3d/mod.rs`: `WorldCamera` carries `DepthPrepass`, near and far terrain use `SurfaceMaterial`, and existing tests pass unchanged. Golden tests untouched.
