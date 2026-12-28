# Licenses

Copyright 2026 Casimir Quinn.

The **code** of Apokruphos is free and open source. The **world of Varif**, meaning its lore, story, art, music and game data, is not. This file says which is which.

## Code: Apache License 2.0

You may use, change, share and sell the code, as long as you keep the credit. The full terms are in [`LICENSE`](LICENSE).

It covers:

- everything in `varif-game/crates/`, and the Cargo files that build it
- the Python tools in `varif-art/tools/`
- the workflows in `.github/`

If you distribute the code or something built from it, changed or not, the license requires you to:

- include a copy of [`LICENSE`](LICENSE)
- keep the copyright and attribution notices in the source
- pass on the credit in [`NOTICE`](NOTICE), in a file, in the documentation or on a credits screen
- say so in any file you changed

This list is a summary. `LICENSE` is what counts.

## World, story and art: all rights reserved

Everything else in the repository is not under the Apache License, including:

- `varif-master/`: the lore of Varif
- `varif-art/`, apart from `varif-art/tools/`: art, references, palettes, icons and the script alphabet
- `varif-game/data/`: people, places, dialogue, quests, maps and other game data
- `varif-game/assets/`: music and textures, apart from the third-party textures below
- `varif-game/docs/`: design documents

The same goes for names, characters and passages of story that appear inside the code. The code around them is open; the writing is not.

You are welcome to download the repository and build the game to play it yourself. To share or reuse any of this material, ask first by opening an issue.

## Third-party material

Third-party material stays under its own license, and nothing here limits what that license lets you do.

- **Textures.** Files in `varif-game/assets/textures/` made from [Poly Haven](https://polyhaven.com) and [ambientCG](https://ambientcg.com) textures. Both publish their textures under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). `manifest.json` in that folder records the file each one was made from; those listed under `polyhaven_1k` and `casimir_1k` were downloaded from Poly Haven.
- **Instrument samples.** Four pieces in `varif-game/assets/audio/music/` (Hyls Too High, The Red Celestia, Utukrotz, The Wilderness Is No Home) were made partly with instrument samples from the MuseScore_General and Fluid (R3) SoundFonts, under the MIT license: © 2000-2002, 2008 Frank Wen; © 2014-2017 Michael Cowgill; © 2018-2021 S. Christian Collins. The music itself is not under that license.
- **Libraries.** The Rust crates the game depends on, listed in `varif-game/Cargo.lock`, each under its own license.
