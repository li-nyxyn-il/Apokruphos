# Placing the figures (U3)

Spec: Notion, "Night Sky, Constellations & Stargaze Mode Spec (Draft)",
section 2. Plan: Notion, "Night Sky and Stargazing: Implementation Plan
(Track U)".

## Steps

1. `view3d/constellations.rs` lays out each night once: the four Akstada and
   ten minor constellations, set on the celestial sphere for that midnight.
2. `star_pass.rs` draws the stars of the layout. The hashed stand-in points in
   `sky_light.rs` are gone, and `SkyLight` no longer lists stars.
3. `SkyLight::of` uses `World::party_latitude`, as the rules do. The drawn sun
   and moon were up to 12 degrees from the ones the rules use.
4. The sky's turn through the year runs evenly. It used to jump a degree at
   midnight.

## Rules

- A layout comes from the game's seed, the night's number and the date. It
  holds from noon to noon, and nothing is saved.
- It is worked out at 40 degrees north wherever the party is, so travel never
  moves one star against another.
- Akstada at midnight: 25 degrees up or more, 22 or more apart, and 12 or more
  from Ilys. Tested over 4,000 nights.
- Minor constellations: 10 degrees up, 16 from an Akstada, 10 from each other.
- Figures are upright at midnight, and never mirrored.
- The angles are PLACEHOLDERs.

## Not done

Figures for the 40 minor constellations: each has a stand-in of three to five
stars, the same every night it is up. Lines and names come with the star
chart (U5).
