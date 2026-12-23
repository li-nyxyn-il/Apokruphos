# Fog only in foggy weather

Casimir asked on 23 Dec 2026 why there is fog in the background, and said yes
to taking it out and letting the weather bring it. It was a test prop from
roadmap step 48: one bank 48 m north of wherever the view starts, under any
sky.

**Done when:** no fog lies on the ground unless the hour's weather is fog, and
then it lies all round the party.

## What changes

- `effects/mod.rs`, `effects/scene.rs`: `FogBank` and `placeholder_fog` go.
  `low_fog` gives the fog round the party's feet when the sky is `Fog`.
- `effects.wesl`, `effects/cpu.rs`: the fog fades smoothly. The spec's six
  steps (Proposed, §1.2) drew rings round a camera inside it. Fire and smoke
  keep them.

## Readings (ASSUMPTION)

- PLACEHOLDER: it reaches 160 m, from 4 m below the feet to 6 m above, at 0.03
  a metre. The distance haze for foggy weather is as before.

## Tests

`view3d/mod.rs`: of all the skies only fog has it, and the party is in it.
Pictures were taken under clear and foggy skies, by day and at golden hour.
