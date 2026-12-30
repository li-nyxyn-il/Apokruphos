# Weapons and metal

Worked example: `varif-art/models/mythic/item_niaviopti.py` (saber, 93 cm, about 900 triangles, 64 x 32 sheet).

## Shape
- Origin in the middle of the grip, blade up +z, the flat facing -y.
- Exaggerate the outline slightly: guard, pommel and tip carry the silhouette at a distance.
- Blade: a few lines along its length (spine, band, fuller, edge), bent along one curve. Texture runs along the blade, one row a line.
- Hard faces on metal, smooth shading only on round stones and pearls.
- Every part is its own closed shape; parts may overlap.

## Making metal look like metal
Dull metal was the user's one correction on the saber. Three things fixed it together:

1. **Metallic 1**, roughness about 0.38. A yellow-grey paint is not gold.
2. **A light and a dark colour side by side**, from the metal's own ramp. White gold is `White Gold Lit` on raised faces and `White Gold` in recesses, with a `Silver Highlight` cutting edge and a dark fuller.
3. **Something to reflect.** The preview scene has a sky and a ground for this. Metal in an empty scene goes black or flat.

| Material | Roughness | Metallic |
|---|---|---|
| White gold | 0.38 | 1 |
| Steel (proposed) | 0.4 | 1 |
| Leather | 0.75 | 0 |
| Pearl, gem | 0.35 | 0 |
| Glowing seat | 0.6 | 0 |

Only white gold has been approved by the user. Treat other metals' colours as a proposal.

## Glow
Faint means a thin seam at about 0.45 strength and a soft tint on what it touches. A bright even stripe looks like a neon ring.

## Highlights
If a flat face turns pure white in the preview, turn the light down or the face away before changing its colour.
