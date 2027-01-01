# varif-game

[[apokruphos-documents-hub]]

The Apokruphos game, as a Rust workspace:
- `varif-core` holds the state and rules of Varif, the world model, as a plain library with no game engine in it.
- `varif-bevy` is the playable game and authoring editor, built in Bevy 0.20.
- `varif-launcher` is the desktop launcher hub for starting the game, editor, and CLI from one window.
- `varif-cli` is the command-line rules tester.

The desktop window icon is the approved **Ecumenci Golden Tree** (`../varif-art/app-icon/`): Bevy and the launcher set it at runtime from the 256 PNG; Windows builds also embed `apokruphos.ico` into the binaries. `apokruphos.icns` is kept ready for a future macOS `.app` bundle (none is wired yet).

## Run it

Install Rust from <https://rustup.rs>, then from this folder:

```
cargo launcher                    # open the desktop hub (game, editor, interactive CLI, and CLI tools; preferences kept in launcher.ron)
cargo test                        # run the core and CLI tests
cargo test --workspace            # include varif-bevy and varif-launcher
cargo bevy                        # play: the Bevy game
cargo bevy -- --edit              # the editor: people, factions, the world and quests
cargo bevy -- --view 3d           # the game with the 3D view (Pixel Vista; W/S walk a road, Shift runs, Tab changes road; right-drag turns the camera, the wheel zooms, V switches first and third person, and N looks up at the stars on a clear night with a Star Chart, where a click picks a constellation and T lets an hour pass; the HUD sets how wide first person is, and O how much is drawn, both kept in settings.ron; F3 shows FPS in either view)
cargo run --release -p varif-bevy -- --capture out   # measure the 3D view: plays fixed camera paths, then writes frame times, pictures and a shimmer score to out/ and closes
cargo bevy -- --portrait item_niaviopti out   # pictures of a model made in Blender, in the game's light by day, at golden hour and at night, then closes
cargo run                         # walk the road at the command line (type `help`)
cargo run -- check-data           # check the data in data/: errors and warnings
cargo run -- check-data --strict  # the same, but warnings fail too
cargo run -- placeholder-maps     # write the old slice placeholder maps (not over the sculpt)
cargo run --release -- survey-water  # find the streams and ponds of the height map
cargo run -- road-shapes          # trace the slice roads' shapes from the map
cargo run -- gen-npcs --place yhlgrym --count 6   # generate NPCs who live at a place
```

The first build of `cargo bevy` takes a few minutes while the engine compiles.

`check-data` loads the data the way the game does.
- **Errors** are what the game refuses to load. A height or biome map in `data/world/maps` that cannot be read (wrong size or kind, a scale that does not divide 744, a colour no biome has) is an error too.
- **Warnings** are worth a look but don't stop it:
  - a faction whose parent has an unexpected kind in the hierarchy;
  - a place no road reaches;
  - a gate that faces a place with no road to it;
  - a person stored somewhere their schedule doesn't put them;
  - a gap in the map layout, or a place sitting off the map;
  - a town grid no part of which is in its place's map cell (744 cells to a map pixel);
  - a road shape whose length differs from `leagues` by more than 25%, or whose endpoint is off its place on the map;
  - dialogue or an item that names a crossing that doesn't exist.

A place no road is meant to reach can be marked `unconnected: true` in `data/world/places.ron` to silence its warning.

CI runs the tests and the check on every pull request.

### Writing tests

Keep the suite lean. A new step should add as few tests as it can while still checking every behaviour it adds.

- **One test per behaviour.** Name it after what the game does, not after the function. Before adding a test, search for one that already drives the same code. Add an assert to it rather than a second test that sets up the same thing.
- **Cases go in a table.** When the same call is checked with several inputs, such as refusals, distances or conversions, write one test that loops over `(case, input, expected)` rows. Each assert message should name its case. Keep one row per branch, not one per example.
- **Test the rules in the small towns.** `crates/varif-core/tests/fixtures/small_towns.ron` stands in for `data/world/towns.ron` in every test of the rules, so that repainting a real town breaks none of them. The real towns are checked by `check-data` and `tests/real_towns.rs`. A site added to a place in `places.ron` needs a cell in both files.
- **Share expensive setup.** If several checks need the same world, chunk or app, run them in one test.
- **Don't test what can't break on its own.** Skip plain getters, constructors that only set fields, derived traits, and serde or Bevy behaviour with no logic of ours.
- **Always keep:**
  - golden and pinned tests (chunk digests, combat logs, hashes), and never change a pinned value to make a test pass;
  - a regression test for every real bug, named after the bug;
  - the tests the wasm32 CI job runs by name (`.github/workflows/tests.yml`).

## Playing the Bevy game

Tap or click the title screen to begin, then choose who your Pylgrym is: name, age, blood, heritage, Akstada, tongues, background and factions. Tap a row to open its list, or tap the name or background and type. **Set out** (or Enter) starts the journey, and **Back** (or Esc) returns to the title. A blank name or a sheet the rules refuse says why and changes nothing. The party starts at Sthepenhall's gate.

**In a town**, the view is the town's walkable grid, with placeholder blocks for now. In the 3D view, a line at the foot names the block you stand beside and its town, such as "Placeholder: Sthepenhall palace".
- **Walk.** Tap the ground to walk there.
- **Talk.** Tap a person to walk over and talk to them.
  - The townspeople idle near where their schedules put them, a merchant at an open stall aside, and walk between sites as the hours change.
  - In a conversation, tap what to say, or **Leave**.
- **The map.** **Map** shows the strategic map from inside the town, and **Town** goes back.

**On the ground** (3D view), the party walks freely:
- Walk through a town, out of its gate, and along whichever road you like, or none. There is no road to choose: the party is on the road it stands on, and at a fork the way you walk decides.
- Step onto any road from open country, or into a town by its gate. The party can camp where it stands.
- Walk up to someone in a town and press **E** to talk to whoever is named at the foot of the view, or click or tap them while the cursor shows.
- In the wild, walk up to things the same way to gather for the camp. **E** fills the flasks at a spring (look for the reeds), picks berries, nuts and leaves, cuts firewood from bushes, stumps and trees, and cuts meat from an animal you have hunted, where it fell. In the rain, stand still away from anything else to catch it in the flasks. One press does it at once, with no time passing on the clock, as far as the packs have room. Plants are named only while you stand still.

- The country is full of animals: rabbits, jackalopes and deer here and there, now and then a great herd of bison on the open land of the valleys, sheep and goats outside the towns, and birds overhead. What lives where goes by the country and the season: one valley has the bison and the next hardly a rabbit, and the grackles pass over by the hundred on their way south in autumn and north in spring, a few weeks at any one place. Shy ones run when you come close, stop once they are well away and look back. Bison and other herd beasts let you walk up to them. A wolf pack does not run until its leader or more than half of it is down. **H** hunts the nearest animal in sight, a great herd's too. A bison, a wild ox or a mammoth runs from you too, but one that you hurt turns on you and fights to the end.
- With rank 2 in Animal Handling you can tame a bison: stand by it and press **E** to hold out food, three times, or fewer with more skill. It follows you from then on. Walk up to an animal that follows you and press **E** to get up on it, or press **Ride**. Everyone in the company needs one to ride. Riding goes twice as fast as walking, on the road and off it, and **Walk** gets everyone down.
- Walk up to a leaguestone and press **E** to read it. You read it if you know its tongue, or else one of the company who does reads it aloud. No time passes.
- **X** (or **Mark a place**) lets you mark a point you can see, such as a mountain: click it and it is on your map, picked and ready to travel to. Right-drag looks round meanwhile, and **X** or Esc leaves it.
- **R** (or **Auto-walk**) walks the way to what you have picked on the map, step by step on the ground, by road or across country. **-** and **=** (or **Slower** and **Faster**) set how fast, from a walk to ten times that, and the same time passes in the game at any speed. Shift hurries at the same pace when you walk yourself. Your own walking keys stop it, and so do arriving, meeting something, tiring out and the last good ground for a camp before dark. It waits while you read the map.
- **M** (or **Map**) takes out the map you carry and holds it up, and puts it away again. Esc puts it away too. The world goes on behind it, and you stand still while you read. It opens at the place where you really are. Starting a fight or a talk puts it away.

**On the map**, which in the 3D view is the one in your hands:
- Drag to pan, or use the walking keys. Pinch or scroll to zoom, or press **+** and **-**.
- Tap a place to select it, then press **Travel**. In the 3D view the way there is inked on the map first, with how long it is and about how many hours it takes.
- In the 3D view, tap anywhere else and that point is pinned instead: **Travel** goes there across country, on foot, whether a road leads there or not, and as near as you can come if nobody could stand there. **Mark it** keeps the point on the map. Tap a mark to pick it, and **Rub it out** takes it off again. Quests and people can put marks on your map too, and those rub out the same way.
- **Watch the way** travels as **Travel** does, but you see it in the world: the country goes by like a time lapse, with the sun crossing the sky. With the map put away and somewhere picked, **Travel** does the same. **M** goes over to the map and back on the way, and Space skips to the end.
- In the 3D view the map comes up close while you travel by it. When the leg is over you stand on the ground again, map in hand, or with it put away if you are where you were going.
- **P** (3D view) turns between the painted map and a relief of the land, which takes the whole screen.
- **Travel** starts from where the party stands. On a road it goes on or turns back, whichever is quicker. In open country it goes on foot to the point of a road that gets you there soonest.
- Each Travel order covers one road leg, at most 8 game hours. Press Travel again to go on.
- The journey plays back on the map. **Skip** jumps ahead.
- An encounter on the road stops on a card. Press **Continue**.

**In a fight in real time** (3D view, on foot):
- The fight begins where everyone stands, in the world you were walking through, and time goes on. You walk as always, slower while you strike or guard. **Left click** strikes or shoots the way you look, holding the **right button** guards, and **V** changes between first and third person.
- **Shift**, held down, sprints: twice as fast as you walk, which catches anything that runs from you. It is tiring. Once you, or the horse under you, have no fatigue left it is only a quarter faster than walking, and the words on the screen say so.
- **Z** puts your weapon away and takes the next one in your packs, which takes most of a second. In **Pack** you can choose which, for yourself or for a follower. Armour and clothes wait until the fight is over.
- **Pack** (**I**), **Journal** (**J**), **Settings** (**O**) and **Pylgrym** open as they always do, and the fight waits while you read. **L** lets go whoever runs, so the Pylgrym's page has only its button here: **Space** pauses and gives you the pointer.
- The mark in the middle of the view is what you aim at, and turns red when a blow would land. **Tab** holds the view on the foe nearest it, so that you circle them as you walk; a quick sweep of the mouse to one side passes to the next foe that way, and **Tab** again lets go. While the fight is paused, **Tab** picks whomever you have clicked.
- With a bow, hold the left button to keep it drawn and let go to shoot. A right click lowers it, and holding it long is tiring.
- **E** reaches for whoever is right in front of you. The bigger, the fresher and the more skilled of you gets the better of it. Someone you hold goes where you look and can do nothing but struggle, and your friends' blows find them easily; but you cannot strike either, it tires you, and a blow you take may shake them loose. **Left click** throws them down, where they lie for a moment, holding the **right button** tells them to give up (the more hurt or afraid they are, the sooner they do), and **E** lets them go. Taking hold of someone who runs stops them.
- **Space** pauses. Everyone stops, the pointer comes back, and the camera comes loose over you: **WASD** fly it, **E** and **Q** raise and lower it, the right button turns it, the wheel goes nearer and farther, and a click on someone follows them. **Space** again goes on.
- Your followers fight in a style until you say otherwise, in this fight and the ones after it. **1** to **4**, or the buttons, set it: **Press on** goes for the foes, **Stay close** fights whoever comes near you, **Hold ground** stays where they stand, and **Keep back** stays away from the foes behind you, to shoot. **F** sends them at the foe you look at, whatever their style, until that foe is down.
- Orders go to all of your followers, or to one: **G** goes through them, and so does a click on them or on their name. A click on yourself chooses all again. While the fight is paused, a right click on a foe sends the chosen at them, and one on the ground sends them there to hold it. A blue ring marks whom you have chosen, a blue square where someone is to stand, and a red ring whom you sent them at.
- Those who lose heart run, and you may chase them as far as you like. Once they are 30 metres off, **L** (or **Let them go**) calls it off, and until you do, or they are caught, it is not over. You get away yourself when everyone after you falls 50 metres behind.
- **Against spirits**, a wraith's touch drains resilience, shown under each name, and a fighter with none left goes down. A blade passes through a wraith. **Q** raises a ward, which makes spirits miss more often for a while, and **X** calls the name of the follower you have chosen, or of the nearest within 6 metres, to ward them. Whoever has a ward stands in a gold ring, and the line under their name says so. If you know the litany, **R** speaks the rite at the spirit you look at, no farther than 8 metres off, and takes three seconds: the first time holds it by its name, in a gold ring of its own, and the second sends it back. You walk slowly while you speak and cannot strike, and going down cuts the words short. Followers who know the litany speak it unasked, and all of them ward themselves when a spirit comes near. Wraiths leave when it is light.
- **On horseback** you and your followers go half as fast again as on foot, and sprinting tires the horse and not you. Half of the blows that land on a rider strike the horse; whoever has it killed under them is thrown, and lies there for two seconds. **H** gets everyone down, which takes a second, and the horses are led away until the fight is over. You cannot take hold of anyone from the saddle.
- Every fight in the 2D view still goes by rounds, below. **Rounds** on the settings page has them all go that way.

**In a fight by rounds** (placeholder fight screen):
- Tap a party fighter, then tap a cell to move there or a foe to strike (or speak a rite at a wraith). One tap on a foe is a whole round of strikes, following them if they step away; put **Hold** after it for a single one.
- Use **Defend**, **Hold**, **Ward**, **Call name** (then tap a companion, to ward them), **Dismount**, **Flee**, **Yield**, **Undo** and **Clear** to shape each 6-sub-step round.
- Press **Go** to commit everyone's orders at once, or **Auto** to let the AI play the fight out.
- Everyone's health is in the panel at the bottom, yours first and the foes' at the side, and a smaller bar hangs over each fighter. As a round plays, what each strike came to shows over whoever it was aimed at: the harm it did, **Miss**, or **Out of reach**. Your party is blue and the foes are red.
- **Pay the blood price** is there before the first round when someone whose kin you murdered attacks you.
- After winning, choose a fate (**Kill**, **Rob**, **Capture** or **Leave**) for each fallen foe. **Capture** shows only while a companion is free to watch them.

**How you fare** is in the panel over the buttons: your level and open wounds, your health, fatigue and resilience as bars, the vitality, willpower and fortitude that come of them, and for how many days or nights the company's food, water and wood last. Fatigue is the strength you have left, so a full bar is well rested. What is low is written in gold and what has run out in red. The panel gives way to talks, fights and pages, and with the map held up only the stores show.

**The other buttons:**
- **Make camp**, **Rest** and **Pack up** handle the night on the road. A camp needs level, dry, clear ground off the road, more of it the more of you there are. Where there is too little, the game says how many would fit and where there is room, and **Rough halt** appears: a night with no tents and no fire, for half the rest. On the ground in the 3D view, **Make camp** first shows an outline of where the camp would stand. The walking keys shift it while you stand still, **Pitch here** agrees to it and **Not here** drops it. The camp then stands in the world, its fires, tents, wagons and animals growing with the company, who sit round the fires. You can walk about in it and talk to them, but not past its edge: **Pack up** first.
- **Evening** opens in camp, where there is time each evening for one thing: a lesson in a tongue, or hearing out someone who would leave. An inn has an evening too, and a rough halt has none. The page also says who does the camp's work, one job to a person, and each press passes a job to the next who is free, then to nobody. The **night watch** keeps wraiths off and captives in, and gets no sleep; it takes one watcher for each fire. The **cook** lifts everyone's spirits a little, if there is food and wood. The **healer** takes half a day off the worst wound among the others. The **scout** gives up half a night's rest and tells you in the morning what sky to expect and whether the day's road is quiet, stirring or has robbers on it. The cook and the healer keep their work at the next camp; ask for the other two anew.
- **Stores.** Each of you, captives too, takes a ration and a flask of water a day, counted at the night's rest, and each fire (one for every eight) a bundle of wood. More than two of you need tents, one for two, or some sleep in the open and rest badly. Past eight, more of you carry no more until a wagon goes with you, one for every twelve beyond the eighth, each with two oxen. The panel over the buttons, your packs and the **Company** page say how long it all lasts, and the camp who has no tent.
- **Leave camp** leaves the camp standing and lets you go on with your five. The tents, wagons and spare animals stay, and you choose how the food, water and wood are shared. Whoever stays lives on what they have, one of them is in charge, and they tell you how it went when you are back; with too little, they go. The camp is marked on the map, with how many are in it and how long its food lasts, and can be picked as a destination. **Your camp** shows how it does, and sends for the company to come to you. Setting out by the map asks first whether to pack the camp up: yes takes you back to it (press **Travel** for each leg), packs it and goes on. It asks once, until you are together again. Captives, the dead and your purse always go with you, and the first payday waits for you.
- **Before dark.** Travel by road stops at the last good ground for a camp in the hour before dark, once a day. Press **Travel** again to walk on.
- **Company** shows while anyone follows you: everyone who does, how long your stores last, and which of them go with you. There is no limit on followers, but no more than five go with you at a time, and only they and you fight, earn deeds and are taken if you lose. Someone who never fights, such as Maikah, can be one of the five and hangs back. You choose in camp, on the road, at a gate or at an inn. In a town the rest wait outside, unless the inn has room for you all (eight).
- **What they care about.** Named companions think better or worse of you for what you do. Each has a few things they warm to and a few they cool at, and the game says when one lands: they saw it, or heard of it. Only those with you see it. The rest hear once people tell a tale of it, and those in a standing camp hear when you are back. The same good act pleases someone once a week; a bad one hurts every time.
- **Spirits and wages.** The **Company** page also says how each follower is and why they came. Hunger, thirst, cold nights, lost fights, deaths and missed wages lower their spirits; good nights, beds and victories raise them. Some came for your sake, some for your name, some for a wage and some because you are going their way. Wages are paid from your purse every Seldyn. Someone who has had enough asks to speak with you that evening, before anyone sleeps, and your answer buys time. If nothing changes they are gone one morning, and a named companion may come back once if you put it right. Nobody leaves in a fight, while you are held, or far from any road.
- **Captives** shows while you have any: who watches each, and letting them go, taking them in or killing them. A guard or a magistrate takes one in a talk, and so do their own people, for a ransom.
- **The dead** shows while someone lies dead where you are, or you carry them: bury or burn them, raise a tomb or keep an urn, take them with you, bring them home, or take what they carried.
- **Clock** switches between turn-based time and real time.
- **Journal**, or **J**, opens the quest journal: open quests, then finished ones, with dated entries, what to do now and which objectives are done. Drag, scroll or use the arrow keys to read on. **J**, **Esc** or **Close** closes it. The real-time clock waits while it is open. A quest shows once you take it up, so a new game says there are none.
- **Pack**, or **I**, opens what the party carries and wears. The buttons at the top of the worn side pick who: the player or a companion. **Hold** (or **Wear**) beside something in anyone's pack puts it on that person, and what was in its place goes back to the packs; **Take off** does the same without a new one. A weapon shows its tier, its skill, its damage, what it adds to the chance to hit, whether it strikes from afar and how many hits it has left. Worn out, it does half the damage and no merchant wants it.
- **Pylgrym**, or **L**, opens the Pylgrym's own page: level and skills, tales about you and where they have been heard, where you stand with the nine Beyonds, and your tongues. **Raise** beside a skill spends a point on it. Beside a Beyond whose Apokruphal teaching you have found are **Adhere**, and then, where they can be done, **Profane rite** and **Renounce**. Beside a tongue is **Master**, when you have what it takes to be a Scholar of it. At the end are the texts you have found: **Read** shows one as well as you know its tongue, and **Study** opens its best translation to a Scholar. It scrolls and closes like the journal, with **L**, **Esc** or **Close**.

**The settings page** (3D view only): **O**, or **Settings** on the bar, sets how much is drawn, for a machine that cannot keep up. A press takes hold at once, beside the page, and is kept in `settings.ron`. It starts with everything drawn. **O**, **Esc** or **Close** closes it.
- **Render distance**: how far the land is drawn, from 512 m to 1,049 km. Each step down costs one level of far terrain less. Haze closes in to hide the edge.
- **Trees and plants**: how far out they are drawn, with the finest ground: 96, 160 or 224 m.
- **Far trees**: how far out trees are drawn one by one: not at all, 512 m, 1 km or 2 km. Past that, woods and their shadows are painted on the land.
- **Shadows**: off, near the party only, or full.

**The dev menu** (for testing by hand): **F1**, the backquote key, or the **DEV** button at the top right, under the compass (the one to tap on a phone).
- **State**: the date, clock, weather, place, journey, fight and party at a glance.
- **Time**: run the clock on (10 minutes to 30 days), jump to the next dawn, noon, dusk or midnight, or set any date and time. With *Simulate* on, a later time is reached by running the clock there, so schedules, wounds, quests and the sky move. Off, or going back, the clock is set outright. Also the clock mode and speed.
- **Travel**: teleport to any place and site, or onto any town cell; travel mode; camp; reveal the whole map or every crossing.
- **People**: anyone's stats, heal, wounds, attitude, spirits and why they follow; join or leave the party, take captive, sell to a slaver, kill or revive, leave their body here, talk or attack.
- **Items**: give or take supplies and goods (any item someone in the world holds can be copied), stock the whole company for a number of days with the tents, wagons and oxen it needs, give a weapon, wear, take off, use.
- **World**: pin the weather, set and clear flags, faction hostility toward the player, commit or pardon crimes, be stopped by the guards at a gate, crossing states.
- **Quests**: start, abandon, or jump any quest to any stage.
- **Combat**: force a road encounter, meet or hunt any beast, end a fight at once, auto-resolve, lift haunts, have robbers stop the party on the road, turn perilous roads on or off, have the party taken captive or let go.

Its changes go to the world as `Command::Debug` (`varif_core::DebugCommand`) through the replay log, so a run that used it still replays. Build without it with `cargo bevy --no-default-features --features editor`.

## Play it in a browser

Every push to `main` that touches this folder builds the Bevy game for the web and publishes it at <https://li-nyxyn-il.github.io/Apokruphos/> (the `Web build` workflow, `.github/workflows/web.yml`).

Two old addresses forward to the front page: `/bevy/`, where the game used to be, and `/egui/`, where the retired egui window was. The new game cannot open saves that window kept in the browser.

The Bevy game draws with WebGPU (from roadmap step 40), so it needs a browser that offers it, such as a recent desktop Chrome or Edge. Other browsers get a notice saying so. Phones are not a target.

In the browser the data is built in. The game saves with **F5** and loads with **F9** (`save.ron`). It also saves itself, before every fight (`save-before-fight.ron`) and after every night's sleep (`save-last-night.ron`), and **Shift+F9** goes back to the newer of the two. The title screen offers whichever of the three there are, the newest first, and shows the Akstada of the newest. If the Pylgrym is killed, a closing page offers them and a new game.

The web build has no files, so the browser keeps the three saves and the settings in its own storage, compressed. They are there the next time the page is opened in that browser on that computer, but they do not move to another one, a private window forgets them, and clearing the site's data deletes them. The game's web build also leaves the editor out.

To try a web build on this computer first, install the web target and Trunk once:

```
rustup target add wasm32-unknown-unknown
cargo install --locked trunk
```

Then, from `crates/varif-bevy`:

```
trunk serve --address 0.0.0.0    # http://localhost:8080, or this computer's address from a phone on the same Wi-Fi
```

## Layout

| Path | What it holds |
|---|---|
| `crates/varif-core` | The library: types, rules, commands and events |
| `crates/varif-bevy` | The Bevy game (`cargo bevy`) and the editor (`cargo bevy -- --edit`) |
| `crates/varif-cli` | The command-line front end and rules tester (`varif`) |
| `crates/varif-gen` | Authoring generators the game never calls: the NPC generator behind `varif gen-npcs` |
| `crates/varif-launcher` | The desktop launcher hub (`cargo launcher`): starts the game, the editor and the CLI and its tools from one window, keeping its choices in `launcher.ron` |
| `data/world/` | The world data, split into eight files the loader joins into one world file: `start.ron`, `regions.ron`, `places.ron`, `roads.ron` (with shapes and any crossings), `cast.ron`, `dialogue.ron`, `towns.ron` (the town grids, placeholders for now) and `water.ron` (rivers and lakes) |
| `data/world/maps/` | The height map (`height.png`, 16-bit grey, black at sea level) and biome map (`biome.png`, indexed colour) the ground is generated from, each with a sidecar (`height.ron`, `biome.ron`) giving its scale, offset and, for height, the height of white; and the biome table (`biome_table.ron`), the 13 biomes and their map colours. The height map is Casimir's rough whole-world sculpt; the biome map is temporary until he paints the real one. How to import a later export, and how to keep the 40,000-foot peak, is in [`data/world/maps/README.md`](data/world/maps/README.md). An optional `overlay.png` lays farmland and marsh over the biomes: an indexed PNG of `biome.png`'s size with no sidecar of its own, painted in the table's `overlays` colours and in its `unpainted` colour elsewhere |
| `data/people/` | One file per person made or edited in the NPC editor, `<key>.ron` |
| `data/gen/npcs.ron` | The NPC generator's data: regions, Lines, given names, held-back and reserved names, roles, address titles and dialogue lines, each with a status |
| `data/factions.ron` | Every faction, its kind, parent, role set, head, hostility, crime kinds, surrender policy and defeat table |
| `data/trade.ron` | What can be traded and its prices, where goods are cheap or dear, the days of rest, and each merchant's stall, if they keep one. Built in, and not kept in a save |
| `data/idles.ron` | What people do while they stay in one place, and who may do it where: by town, region, kind of site, faction and heritage. Built in; a new idle is a new entry |
| `data/camp/` | Fireside talks, one to a file: who each needs, what it asks for, and what is said. Built in; how to add one is written at the top of `donold-awake.ron` |
| `data/combat.ron` | The numbers of a fight in real time: how often a blow misses, glances or lands clean, how long each kind of weapon takes and how far it reaches, how fast everyone goes, and how far off those who run must be before you may let them go. Built in |
| `data/arms.ron` | Who carries which weapon: by faction, by office, or by words in their title or background. Each is a kind of weapon (the `arm` of goods in `data/trade.ron`), and `tiers` says how often it is a crude, common, fine or masterwork one. Built in |
| `data/ai/` | Built-in enemy combat AI tables: `archetypes.ron` and `difficulty.ron` |
| `data/mobs/` | Built-in species definitions (`<key>.ron`) for animals, mounts, wraiths and kryptids in fights |
| `data/gather.ron` | What can be gathered in the wild: which props give food or wood, how much, in which seasons and how soon it grows back; how many days the flasks hold. Built in, and not kept in a save |
| `data/leaguestones.ron` | The leaguestones with something carved on them: beside which road or near which peak each stands, and its inscriptions. No stone's height is written down, so sculpting the height map moves them with it. Built in |
| `data/render/audio.ron` | Music tracks, buses, exclusive cues, the ambient pool and its biome weights, and one-shot arrival cues. Crossfade between songs is `crossfade_secs` |
| `assets/audio/music/` | The `.ogg` Vorbis tracks named by `audio.ron` |
| `data/map_layout.ron` | Where each place is drawn on the strategic map, in pixels of the Umbara map |
| `data/umbara_roads_only.png` | The Umbara roads-only map, built in as the strategic map's background |
| `assets/sprites/` | The images an NPC can be shown with, picked in the editor's Sprites tab (empty placeholder folder for now) |
| `docs/quests/` | Worked example quest (`example-gate-word.ron`); the live quests are in `data/quests/` |
| `docs/superpowers/plans/` | The plan and findings of each roadmap step |
| `docs/superpowers/specs/` | Design specs for the NPC editor, factions, faction hierarchy and quest system |

Inside `varif-core/src`:

| File | What it holds |
|---|---|
| `world/` | `World` and its tables: places, roads, people, the party, active fight, haunts, carcasses, quests, the journal |
| `skills.rs` | The eight skills, what each rank gives, and how companions choose |
| `tongues.rs` | How well a tongue is held, from 0 to 7, and the ways of learning one |
| `deeds.rs` | Deeds, each counted once for each person, and the levels they pay for |
| `command/` | `Command`, `Event` and the rules in `World::apply`, one file per area (travel, camp, party, items, violence, the dev menu's `DebugCommand` and more) |
| `data/`, `world_dir.rs` | Loading and saving a world from its data files |
| `save.rs` | `GameSave`: the whole world, and the walked ground's state, for the Bevy game's saves |
| `checks.rs` | The data checks that warn without refusing |
| `authoring.rs` | `AuthoringDoc`, exact-inverse edits, and undo/redo shared by the editor |
| `calendar.rs` | `Date`, with eight months and five weekdays |
| `units.rs` | `Distance` (walk-minutes, 60 to the league) and `GameMinutes`, kept apart, and the paces of each travel mode |
| `fatigue.rs` | Fatigue by the game minute, and rest |
| `pump.rs` | The clock pump: the real time a host's frame hands to the world clock |
| `replay.rs` | The replay log of commands and elapsed time, which plays a run again exactly |
| `space.rs` | Unified world coordinate frame (`WorldCell`, `ChunkCoord`, 744 cells per map pixel, 32×32 chunks) |
| `maps.rs` | Height map (16-bit greyscale), biome map (indexed PNG), and 12-biome table loaders |
| `packed_heights.rs` | The height map packed small and exactly for the web build, which `build.rs` makes from `height.png`, and read back |
| `road_shape.rs` | Road polylines, strategic-map tracing, terrain drafting and length checks |
| `chunk.rs` | The chunk generator: each 32×32 chunk's absolute heights, ramps, cliffs, water and dithered biomes from the maps and a seed |
| `way.rs` | The quickest way onto a road and on to a place from where the party stands, and travel along it |
| `road_raster.rs` | Road shapes laid as road cells across chunks, starting at town gates, with stairs on steep pitches and bridges over water |
| `scatter.rs` | Props scattered on the generated ground from a biome rule table, seeded and evenly spaced, blocking ones in the rule layer |
| `stamp.rs` | Town grids laid on the generated ground, with the gate check rerun on the ground |
| `town.rs` | Town grids, positions in sixteenths of a cell, and walks across a town |
| `town_fill.rs` | The town kit: lots (`+`) in a town grid filled with streets joining every site to a gate, and house blocks |
| `schedule.rs` | Where an NPC is, as a repeating cycle of spans |
| `trip.rs` | NPC trips that replan when a crossing changes, and dismissed followers travelling home |
| `crossing.rs` | Bridges, fords, ferries and the other crossings, with their state |
| `knowledge.rs` | What the player knows: known crossings, explored map cells and the marks on their map |
| `trail.rs` | The way to a place or a point as it is walked on the ground, cell by cell, round what stands in the way |
| `marks.rs` | Marks on the player's map: what one is, rubbing one out, and whether the party is near a spot |
| `across.rs` | The way on foot across country to any point, and travel along it |
| `nav.rs`, `nav/hpa.rs` | Pathfinding over the macro grid: A\* and HPA\* (used by road-shape tracing/drafting; off-road travel to a road searches the same costs) |
| `camp_ground.rs` | Room for a camp: where its fires, tents, wagons and animals stand on the generated ground, and what to say when there is no room |
| `provisions.rs` | What the company eats, drinks, burns and sleeps under, how long its stores last, and how many wagons it needs |
| `cares.rs` | What each companion cares about, who sees it or hears of it, and how far it moves their regard |
| `staying.rs` | Why each follower stays: their spirits, their reason, paydays, the warning, the leaving and the one return |
| `evening.rs` | The evening in camp: what it goes on, and who watches, cooks, tends and scouts |
| `talks.rs` | Fireside talks: what one can ask of the camp, the night and the last few days, which is told, and who speaks (data in `data/camp/`) |
| `standing_camp.rs` | The camp left standing: who and what stays in it, how it lives without the player, the way back to it and sending for it |
| `camp_seats.rs` | Who sits where round the camp's fires, by how they regard the player |
| `taming.rs` | Taming a wild animal by hand, and getting up on one that can be ridden |
| `ranges.rs` | Which animals live where, and how many: countries that differ, and change by the season |
| `migration.rs` | Where the grackles are on a day of the year |
| `stable.rs` | The horses, oxen and wagons the party owns: what each way of travelling takes, where a wagon was left, how much the party can carry, and what an old save is given |
| `trade.rs` | Goods, prices, merchants and how their stalls refill; `command/trade.rs` closes a deal |
| `arms.rs` | What weapon someone takes up when a fight begins or they join the party, from `data/arms.ron`, and how weapons wear |
| `layout.rs` | Where places sit on the strategic map, for the front ends |
| `character/` | The shared sheet: role, factions, attitude, sex (when known), blood, heritage, akstada, tongues, vitals, wounds, inventory |
| `faction.rs` | Faction hierarchy (Umbara, Pynumbri, provinces, counties, Lines, orders), roles, heads, hostility, surrender and defeat tables |
| `crime.rs` | Crime ledger, severity, decay and grievance propagation up the faction tree |
| `company.rs` | Everyone who follows the player, the five who go with them, and who of those fights |
| `captives.rs` | The party's own captives: who watches them, how they get away, and what can be done with one |
| `burial.rs` | The dead near the party: each people's custom, carrying them, bringing them home, and the marks they leave |
| `slaver.rs` | Selling a captive to a slaver, what it costs, and having them back |
| `law.rs` | What a town asks for the player's crimes, the stop at its gate, and paying or serving |
| `vengeance.rs` | Those whose kin or lord the player murdered: who they are, what they say, and paying them |
| `robbers.rs` | Robbers on the road: when they turn up, what they ask, and each road's band |
| `idle.rs` | Idling: which idles are open to a person where they are, and how they saunter round the place their schedule names (data in `data/idles.ron`) |
| `npc.rs` | Whether an NPC will talk, and what can be said to them |
| `dialogue.rs` | Dialogue trees: entries, nodes, topics and choices, with their `Condition`s and `Action`s |
| `interpret.rs` | Who understands whom: shared tongues, interpreters, and the talk held by pointing |
| `mythos.rs` | Tales of the player: how far each has travelled, the Mythos Level it makes in a town, and what strangers and robbers do about it |
| `library.rs` | Texts and their four passes, which words a learner reads, the Scholar's study of a text, and what level 7 of a tongue takes (data in `data/texts.ron`) |
| `apokrupha.rs` | Apokruphal teachings: finding one, adhering to it, its profane rites, being seen, and renouncing it (data in `data/beyonds.ron`) |
| `favor.rs` | Divine Favor: nine standings, the gifts they bring, the Insights that raise them, the grave acts that lower them, and penance (data in `data/beyonds.ron`) |
| `quest/`, `quest_data.rs` | Branching quest state machines, triggers, dynamic dialogue topics and RON loading |
| `journal.rs` | What the quest journal shows of each quest the player knows of |
| `pylgrym.rs` | What the Pylgrym's page shows: level and skills, tales, the nine Beyonds, tongues |
| `combat/` | Fights in real time (`live/`), the simultaneous 6-sub-step combat resolver, enemy AI planner, reach zones/tactics, fates, wounds, wildlife, spirits/mounts and haunting (C1–C8) |
| `mob.rs` | Mob species definitions (`MobDef`), carcasses, protections and offences |
| `region.rs` | Regions, as data |
| `rng.rs` | The seeded SplitMix64 random number generator and keyed `derive` streams |
| `sky.rs` | The night sky: four Akstada and ten minor constellations a night, turned at noon |
| `ids.rs` | `PlaceId`, `SiteId` and `PersonId` |
| `sandbox.rs` | A scratch world to test one person's conversation or a quest in the editor |

Inside `varif-bevy/src`:

| Path | What it holds |
|---|---|
| `game/` | The world as a resource, the one place commands are applied, the view mode computed from the core, the clock, playback of travel, the HUD's actions, and saving and loading (`save.rs`, F5 and F9, and the autosaves) |
| `storage.rs` | Where the saves and the settings are kept: files on the desktop, the browser's storage on the web |
| `render/view3d/` | The 3D Pixel Vista view: the canvas, ground and far vista, the surface ID and outline passes, the sky light, the camera rig, compass and altitude meter, the party and townspeople stand-ins, the strategy map and the town kit |
| `render/view2d/` | The 2D view until Pixel Vista step 72: isometric coordinates, the strategic map, the town view, the townspeople and the DX12 sprite shader workaround (`sprite_dx12.rs`) |
| `render/` | The rest of the screen: the placeholder fight screen (`fight/`), the HUD, the dialogue overlay, the quest journal, the Pylgrym's page (`pylgrym.rs`), character creation (`creation/`), the closing page (`closing.rs`) and the F3 frame-rate readout |
| `dev_menu/` | The dev menu for testing by hand (the `dev-menu` feature), one file per tab |
| `input.rs` | One pointer for mouse and touch: tap, drag and pinch |
| `editor/` | The editor: People, Factions, World, World view, Quests and Terrain modes. `world_view/` flies over the real ground at any scale; `terrain_mode.rs` holds the ground being sculpted, which both share |

## Editing NPCs, factions, world and quests

The Bevy front end has an editor for people, their conversations, the factions, the world's places, roads and regions, and branching quests:

```
cargo bevy -- --edit                    # edit the data in data/ (the world folder data/world)
cargo bevy -- --edit path/to/world      # or another world folder (or a single world file)
```

Plain `cargo bevy` is the game.

**The editor's layout.**
- The left side lists everyone, with New, Duplicate and Delete, and shows the selected person's problems under the list.
- Its tabs are Sheet, Inventory, Location (with the schedule), Factions, Sprites and Dialogue.
- **The Location tab's timeline.**
  - The round is drawn as a bar of span blocks, coloured by place. Hover over a block for its hours and where it is.
  - A scrubber runs over the day a new game starts on, or the whole round when it is longer. Under it is everyone in the list at that hour, gathered by place and site, then by road, then the party. Moving the scrubber shows people walk between sites; click a name to open that person.
  - "Set post from schedule" puts the person's post where their schedule has them when a new game starts. That fixes the "stored somewhere their schedule doesn't put them" warning.
  - A travel span's Road is picked from the world's roads, either way, and the span then ends where its road does.
- Save is refused while the person has an error.

**Where files go.**
- Save writes one file per person, `data/people/<key>.ron`, beside the world folder.
- People mode never writes the files in `data/world`. World mode writes `regions.ron`, `places.ron`, `roads.ron`, `towns.ron` and `water.ron` there, and `data/map_layout.ron` beside it (see below). Quests mode writes one file per quest under `data/quests/<key>.ron`.
- A people file replaces the person with the same key in `data/world/cast.ron`.
  - To change someone who is already there, such as Jhonnohj, open them, edit, and save.
  - The editor then says the copy in `world/cast.ron` is shadowed, and you can delete it by hand.
- Two files with the same key is a load error, and so is a file whose name is not its key.
- The command-line program and the Bevy game both read `data/people/` and `data/quests/`, and the web build embeds them.

**Factions.** `data/factions.ron` holds the full faction hierarchy (Umbara, 11 Pynumbri, 28 provinces, 73 counties, 28 Lines, plus orders and other factions), shared `role_sets`, and `crime_kinds`. Each faction has:
- a `key`: lowercase letters, digits, `-` and `_`. People, quests and dialogue refer to it.
- a `name`, optional `kind` (`Umbara`, `Pynumbra`, `Province`, `County`, `Line`), and optional `parent`;
- `joinable` and `active` (defaults to true; `active: false` marks factions not in play in 192 zdy);
- an optional `role_set` and custom `roles`, plus an optional `head` (the key of the person who leads it; must belong to the faction);
- optional `surrender` policy and `defeat` table (inherited from parent; used by combat aftermath);
- free-text `notes`;
- a `hostility` map: this faction's index toward each faction named by key.

Hostility runs from 0, the most hostile, to 100, the least. `default_hostility` is the index of any pair the file does not name, and a faction toward itself is always 100. Crimes lower felt hostility and decay over time across the faction tree. The `player` faction must be there; it cannot be joined, renamed or deleted.

**Factions mode.** The selector at the top of the left panel switches between People, Factions, World, World view, Quests and Terrain.
- **The list.** Factions mode lists the factions with New, Duplicate and Delete, and shows the file's problems under the list.
- **Editing a faction.** The right side edits the selected faction:
  - its key. Rename changes it in every person and conversation that names it.
  - its name, kind, parent, joinable, active, notes and head;
  - its members. A click opens that person in People mode.
  - a hostility grid: this faction toward each other faction, and each other faction toward this one, each a number from 0 to 100. A grey number is the default. Set it to give the pair a number of its own, and reset to go back. The file's default is at the top.
- **Saving.** Save factions is refused while the file has a problem or nothing has changed.
  - A rename that changes people marks them as edited and lists them in the status line.
  - Save factions then writes `factions.ron` and those people's files together, checking them as a set first. If the check fails, it writes nothing.
- **Deleting.** Delete is refused while a person, a conversation or the main data file still names the faction, and the status line says which.
- The editor never edits the main data file, so a faction it names cannot be renamed here.

**World mode.** The selector's third choice edits the world folder's regions, places (with their sites) and roads.
- **The left side.** Places, Roads and Regions, each a list with New and Delete; Undo and Redo (Ctrl+Z, and Ctrl+Y or Ctrl+Shift+Z, while no field has the focus); Save world; and the problem list, which is the loader's check and the data warnings, worked out again after every change.
- **The forms.**
  - A place: key, name, kind, region, unconnected, temple, notes, its sites, and the roads that reach it. A place's first site is its gate, and a gate lists the places whose roads come in by it.
  - A road: its two ends, leagues, encounter chance and notes. Crossings and leaguestones are kept as they are; edit them in `roads.ron`.
  - A region: key, name, notes and the places in it.
- **Undo.** Typing into a field, or dragging a number, is one undo step from when it starts to when it stops.
- **Keys.** A key something names is shown as plain text, with what names it when you hover over it, and its row cannot be deleted. Roads, gates, the start, a town grid, people and their schedules, and the places in a region all count.
- **The Map view.** Form | Map at the top of the right side switches to the strategic map, with the roads and places on it. A place `map_layout.ron` leaves out is drawn hollow, where the game would put it.
  - **Select:** click a place or a road to pick it, drag a place to move its spot (one undo step a drag), drag the empty map to pan. Scroll to zoom.
  - **Draw road:** click a place, then another. The road's length comes from the map at 3.2 pixels a league; its encounter chance is the core's default for a new road. Esc stops the tool.
  - The place form shows where the place is on the map, with Show on map.
  - Save world writes the layout into `map_layout.ron` a line at a time, keeping its comments. A running native game watches that file and moves its dots when it changes, with no restart.
- **The Town view.** Form | Map | Town: Town paints the selected place's town grid, the rule layers the town walk uses.
  - The grid is drawn top-down, a square a cell. Cells are shaded by height, blocked cells crossed out, ramps hatched, and an open cell no gate reaches is outlined in red. Sites are labelled dots, and gates are red.
  - **Layers:** Walkable (open or blocked), Ramp (on or off) and Sites (pick a site, then click the cell it stands on). A town that stands on the world's ground has no Height layer: shape its ground with the terrain brush. An old terraced or draped grid still has one. Click or drag to paint; one stroke is one undo step.
  - **Size:** Resize grows or shrinks the grid at its east and south edges. A shrink is refused while a site stands on a cell that would go.
  - **Making and deleting:** Delete grid removes it. The place form's "Make a town grid" makes a blank one: flat and open, the gates down the west edge, the other sites in rows, and its origin from the map at 744 cells a map pixel. A site added to a place with a grid stands on a free cell at once.
  - The problem list shows any site that is blocked, off the grid or out of reach of a gate as you paint.
- **New places** go at the end of the list, so the places a saved game knows by number keep their numbers.
- **Saving.** Save world is refused while there is an error. It writes only the files that changed, then the other modes check against the saved world.
- **Notes, not comments.** The four files are rewritten whole below their opening comments, so a note on one entry goes in its `notes`. The comments that were on single entries are now their notes.
- World mode saves only into a world folder, not a single world file.

**World view.** The selector's fourth choice shows the actual world in 3D: the ground the game generates, with its terrain edits, roads, water and towns, from the whole map down to a single chunk.
- **Getting about.** Drag to move, right-drag to turn and tip, and turn the wheel to close in on what is under the pointer. W A S D, Q and E work too (Shift is faster), and a double-click closes in. The buttons set how many miles the view is across.
- **Go to** finds a place or a road by name, a chunk by its two numbers (`25973 30300`), or a cell (`cell 831150 969620`). The bar along the bottom says which chunk and cell the pointer is over, its height and its biome.
- **Detail** sets how finely the ground is drawn. The ground is drawn in pieces that get coarser with distance, up to a limit, so the whole map costs the graphics card about as much as one street. The panel shows how many triangles that is. If it is slow, pick Low; for pictures, pick Highest.
- **Colours:** the biomes, bands of height, the painted map laid over the ground (to trace its rivers and roads), where a person can walk (ramps yellow, cliffs red, blocked black), or the terrain edits (raised red, lowered blue, painted green).
- **Terrain and biomes** is Terrain mode's brush, used on the ground itself: Raise, Lower, Smooth, Flatten and Paint biome, up to 48 cells from its middle. Hold it still to go on raising. Undo, Save, Bake and Clear region are the same ones as in Terrain mode, on the same edits.
- **Roads** draws roads on the ground by hand. Click a place, click the ground to plant nodes, and click another place to finish. Between one node and the next the editor finds the most walkable way: round water, ledges and towns, along valleys, and up a mountain in switchbacks. That line is the road.
  - Click a road to pick it. Drag a node to move it, or drag the road itself to pull it another way; click the road to plant a node, and right-click a node to take it out. Only the stretches that touch the node are found again.
  - A picked road that only has its line on the strategic map can be laid on the ground: **Find the way** goes from end to end, and **Nodes from the map** plants nodes along the map's line first, so that the road keeps to it. Roads with no line at all are listed in the panel.
  - The panel says how long the road is, how much it climbs, and what it crosses: water (on bridges), ledges (with stairs) and towns.
  - Undo, Redo and Save roads are World mode's. A laid road's leagues, its shape on the map, and where its crossings and leaguestones stand follow from its line.
- **Rivers** draws a river from its source to its mouth. Click where it rises, click on down, and end it with Enter, a double-click, or a click on the sea, a lake or another river. Between nodes it finds the way water would run, and then it lies in a bed of its own that never runs uphill.
  - Drag a node, or the river itself, to pull it another way; right-click a node to take it out; click a node to set how wide the river is there.
  - The panel says how long it is and how far it falls, and warns where it had to cut a deep gorge through rising ground.
- **Lakes** makes one of two ways. **Fill a hollow** fills the low ground clicked to a depth, and says so if the water would run away. **Draw a shore** takes its corners by hand. A picked lake's corners can be dragged, and the height its water stands at changed.
- Streams, side rivers and ponds are not drawn by hand: `survey-water` works them out from the height map and keeps them in `data/world/maps/streams.bin` (see `data/world/maps/README.md`). Streams, and the fords of rivers up to about 130 m wide, are shallow: people and animals wade them. Wider or deeper water needs a bridge.
- Rivers and lakes are saved in `data/world/water.ron`, never in the height map: moving or deleting one gives back the ground it lay on. Roads cross them on bridges, nobody can walk into them, and the 3D view's travel map draws them (like roads, once the game is built again).
- **Towns** builds a town where it stands. Click a town, or pick it from the list. A town is a region of the world with an outline round it, and what is in the region is saved with the town by where it is. A step is one undo, and Save towns writes them.
  - **Pick and move:** click a building, a gate or a site, and drag it. A picked building can be renamed, made taller, turned (R), copied and taken down (Delete). Drag the region's edge to make it bigger or smaller; an edge will not cross a site.
  - **Building:** choose a kind or type a name, set its width, depth and storeys, turn it with R, and click to put it up. The outline is red where another building or a site is in the way. The region grows to hold it.
  - **Street** and **Wall:** click along the line, then press Enter or double-click. A wall leaves a way through at each gate.
  - **Ground:** drag to lay paving, open country, fields, water, stairs, walls, or lots that fill themselves with houses.
  - **Gate or site:** click where it stands. It joins the place's list of sites, and a road that faces the gate comes to it there.
  - **Found a town:** pick a place that has none, or name a new one, then click where its middle is to be.
  - The status line says so when a site is cut off from every gate, or when a town would run into another.
- To change the ground under a town, use the terrain brush as anywhere else: Flatten makes a level spot for a building, whose roof otherwise steps down the slope with the ground. When you save it, the town's copy of the ground is taken again.
- From far off heights are drawn up to 6 times over, or the mountains would look flat. "Raise heights from far off" turns that off.

**Quests mode.** The selector's fifth choice authors branching quests stored in `data/quests/<key>.ron` (see `docs/quests/example-gate-word.ron` for a worked example).
- Its tabs are **Overview**, **Stages** (ordered exits, triggers, guard conditions, actions and objectives), **Graph** (visual branch graph), **Dialogue** (dynamic topics attached to NPCs while a stage is active) and **Test** (a scratch world bench to fire triggers, advance time, kill/attack people and step through stages).

**Saves keep their own factions.** A saved game carries its own faction table and hostility, so editing `factions.ron` affects new games only.

**Sprites.**
- Put images in `assets/sprites/`.
- In the Sprites tab, give each sprite a name ("portrait", "token", "hostile"), pick its file, and set a frame grid if the image is a sheet.
- A dialogue node can name one of these to be shown while it is on screen.
- The game does not draw them yet; the town view uses placeholder figures.

**Dialogue.**
- A tree has entries and nodes.
  - An entry picks the node a conversation opens at: the first whose condition holds.
  - A node has the NPC's line and the player's choices.
- A choice has a condition, a list of actions, and a next node, or none to end the conversation.
- A node nothing leads to is a warning.
- A talk needs a tongue both sides hold at level 3 or better, or someone in the party who holds one with each of them and interprets. Without either, the player can only greet and trade by pointing. A line can ask for the level (`Tongue`) or for an interpreter (`Interpreted`). Someone whose sheet names no tongue can be talked to by anyone.
- Someone without a tree talks through flat lines (`dialogue` in their file, and `data/world/dialogue.ron` for everyone). A line with the `Farewell` bucket is not offered: it is what they say as the player leaves. Their own come before the general ones, and several take turns by the day.

Conditions: Always, All, Any, Not, Attitude, Hostility, Friendliness, Bucket, FactionHostility, IsFactionHead, HasRole, IsWithin, FactionActive, OpenCrimes, IsFollower, InParty, Recruitable, Dismissed, PlayerHas, NpcHas, CanPay (the party's coins are worth this much copper), AkstadaUp (the sign is one of tonight's four), Flag, HourBetween, PartyAtSite, Knows (the player knows a crossing or has explored an area), QuestAt, QuestRunning, QuestEnded, QuestVisited, ObjectiveDone, HasTopic, PlayerInFaction, PersonDead, Tongue (the level the talk is held at), Interpreted (through whom), Mythos, KnownFor (honoured or feared here), HeardTale, Favor (the standing with a Beyond), Adheres (to a Beyond's Apokruphal teaching), HoldsText and About.

Actions: ChangeAttitude, SetAttitude, ChangeHostility, GiveItem, TakeItem, Pay (copper, in any coins, with change), GrantItem, Recruit, Dismiss (the follower leaves and travels home), Reveal (tell the player of a crossing or an area, or put a mark on their map), Unmark (rub a mark off it), SetRecruitable, SetFlag, ClearFlag, WriteJournal, StartCombat (opens a fight), AssignRole, RemoveRole, RecordCrime, PardonCrimes, StartQuest, SetQuestStage, RevealQuest, FailQuest, Signal, AddTopic, RemoveTopic, JoinFaction, LeaveFaction, StartTale, Insight, GraveAct (on a choice only; the player is warned first), FindTeaching (the player finds a Beyond's Apokruphal teaching), FindText (the player finds a text in `data/texts.ron`), ScholarTask (the player has done the task that level 7 of a tongue asks for), TeachLitany (the NPC teaches the player the litany; offered only when the NPC knows it), WaitUntil (time passes to the next time the clock reads this hour), WoundPlayer (leaves the player an open wound), LiftHaunt (the NPC lifts the player's oldest haunt over an evening; offered only by a Kraiark who knows the litany, while something haunts the player), RepayDebt (pays back a ransom; offered only by someone the player owes), AnswerToLaw (the player gives themselves up, or pays; offered only by a guard or a magistrate, while the town has something against the player), GiveUpCaptive (hands over a captive or takes a ransom for one), SellCaptive and BuyBack (sell a captive, or have one back; offered only by a slaver).

**Test pane.** On the Dialogue tab, the panel on the right runs the person's conversation in a scratch world.
- **Setting it up.** Set:
  - their attitude and their faction's hostility;
  - the hour;
  - whether they follow the party;
  - which flags are set, separated by commas or new lines.

  Then press Start.
- **Running it.** Their line shows with the player's choices as buttons. A log below lists what each choice did. An error, such as them having nothing to say, shows in red.
- **Edits.** Restart begins again. Edits to the tree do not carry over by themselves; the pane says "Restart to pick up edits".
- Testing never changes the people in the editor or any file.

## How it works

- **One struct holds everything.** `World` is the whole state, and saving is writing it out.
- **Things refer to each other by ID.** A person stores a `PlaceId`, not a reference to a place.
- **Change goes through commands.** A front end calls `world.apply(command)` and gets back a list of events, or an error that changed nothing. In the Bevy game, `apply_commands` is the one system that does this.
- **It is deterministic.** The random number generator is part of the world, so the same seed and commands always give the same history. The replay log plays a run again exactly.
- **The view follows the core.** The Bevy game computes its mode from the world, and it draws the party and the townspeople where the core puts them. It never moves anyone itself.
- **The calendar and the clock.**
  - Eight months of 50 days make a 400-day year. The week is five days, Arden through Seldyn.
  - A day is 24 hours of 60 minutes. The date, hour, minute and second are one clock on the world.
  - In **real time** the host hands elapsed time to the clock through the pump, second by second.
  - In **turn-based** time the clock moves only when a command spends time, or on an explicit step.
  - The time scale, 1 to 60, is how many game minutes pass in one real minute. It does not shorten camp, sleep, travel, wait or step.
- **Fights in real time** (`varif_core::combat::live`, numbers in `data/combat.ron`). A fight on the ground the party walks plays in ticks, 20 a second (`World::fight_on`), with the player's hands as its only input, so the same hands on the same ground always give the same fight. `sim-arms` in `varif-cli` plays such fights by themselves, to weigh the kinds of weapon against each other and a party against more and more foes (`combat/live/bouts.rs`). Everyone has a place in 1024ths of a cell, a way they face, and what they are doing: ready, winding up, recovering or guarding. Health, wounds, weapons, morale, breaking, yielding and fates are those of the rounds below. The chance to hit is the chance of a clean hit; what is left is misses and glancing blows for half the damage, and a fighter whose chance is 75 or better never misses. A guard turns a blow from the front to a third of its harm. Arrows fly, and strike the first body in their way, friend or foe; the player's bow stays drawn while the button is held (`Hand::hold`), at a point of fatigue every half second; a blade never strikes its own side. Wards, names and rites are spoken while the fight goes on (`speech.rs`, `Hand::speak`): a ward or a name takes 2 seconds and a rite 3, at half pace, with the odds, the wards' length and the binding of the rounds below. Riders go at the horse's pace, and a fight in camp or beside a caravan is fought among the tents and wagons. A fight begun by rounds is finished by rounds.
- **Combat by rounds resolves one round at a time** (`varif_core::combat`, from the Combat Spec in the Design Bible). Every side plans a round of orders at once; the round then plays out in 6 sub-steps of one game second, everyone acting together.
  - Orders: move to a cell, follow a fighter, attack (light, heavy or a shot), defend, hold and flee. One standing condition per round can replace the rest of a plan.
  - Fighters may pass through each other mid-move. Only where they end the round is settled: a fighter on its own start cell keeps it, then momentum, size and a keyed draw decide, and losers walk back along their own path.
  - Every random draw is keyed from the fight's seed, the round, the sub-step, the fighter and what the draw is for, so the same seed and plans always give the same log.
  - In the world, a fight opens when someone is too hostile to talk to, when a dialogue choice starts combat, or when the player attacks someone (`attack` in the command-line game). The clock turns turn-based until it ends, and each round spends 6 game seconds.
  - The party plans with `SubmitPlans`; `AutoResolve` plays the fight out. The enemy planner (`plan_side`, from the NPC Combat AI design) plans every other side from the fight as it stands, never from the party's orders, and plays the party too in `AutoResolve`. Each fighter has an archetype: a bandit is a Raider (goes for the weakest, breaks early, runs when hurt), a holder of a `guard` role a Guard (holds its post, never leaves its leash, steady), anyone else a Brawler (presses in, defends when hurt), and animals in `data/mobs/` use Beast or PackHunter. The planner works out where each opponent could stand and strike on each sub-step (its reach zone), plays each opponent three ways (it holds, closes or steps back, weighted by what it did in its last 2 rounds), and scores a short list of plans (strike, close in, wait on guard, intercept, flank, kite, break off, defend) by expected damage dealt against damage risked. The side picks one target to focus, stops sending fighters at it once their expected damage passes 130% of its health as seen, and gives each fighter its own cell beside it. Health is seen only as a band of four. Morale starts at willpower, falls with hits, lost health bands, fallen allies and being outnumbered, rises while the side's leader stands (the player leads the party, the person the fight is with leads the foes), and a fighter at or below its break value may break. A broken fighter runs for an exit; if an opponent could strike it on the way it first backs off to the safest cell and runs the next round. A person who is cornered (the way out is cut within 3 sub-steps, or there is none, or the leader is down and fewer than half the side stand) may yield instead (`Order::Yield`): they leave the fight where they stand and nobody strikes them. Whether a faction's members may yield is its `surrender` setting in the factions file (inherited from the parent; yes when none says). Animals never yield. When a leader falls or half a side is down, everyone left on that side rolls morale. The PackHunter archetype (used by wolves and other pack predators in `data/mobs/`) stalks at Far until its pack is in position, breaks with its pack, and breaks when outnumbered. Left alone for 2 rounds a broken fighter rallies. Each round reports why each planned fighter did what it did, after it is played. The Bevy game has a placeholder fight screen (combat spec C4): the field as a grid, with the chosen fighter's range bands and the party's planned paths drawn on it, and a timeline of the round's 6 sub-steps for each party fighter. Tap one of the party, then a cell to move there or a foe to strike it (closing in first when it is out of reach); Defend, Hold, Flee and Yield add those orders, Undo and Clear take them back, Go commits the round and Auto lets the fight play out. A fighter whose last order is a strike goes on striking for as long as the round has room (`follow_through`). The preview holds every target still, because the enemy's orders are hidden. Each played round is then shown back one sub-step at a time, with Faster and Skip.
  - Fighting back, and harming a bandit, is no crime; the player's first strike at anyone else is an assault.
  - When a side wins, it decides what happens to everyone on the losing side who went down or yielded (combat spec C6): Kill, Rob (their coins and trade goods are taken, and any horse beyond the first; never worn gear, food or a story item), Capture or Leave. Someone the party captures walks with it, bound (below). When the party wins, the fight waits for the player's `ChooseFate` for each fallen foe (`fate` in the command-line game, the Kill, Rob, Capture and Leave buttons on the Bevy fight screen). When another side wins, it draws each fate from its faction's defeat table (`defeat` in the factions file, with a row for the player and one for followers, inherited from the parent): the default 70 times in 100, otherwise another allowed fate. Bandits rob by default; a faction with no table anywhere above it allows Rob, Capture and Leave and means Leave. Killing someone is murder and robbing them theft when the player does it, except that killing someone whose side opened the fight is self-defence and harming a bandit is no crime. A party member who yields may be refused: the party always takes a yield, but another side takes it only when the fate it means for the yielder is not Kill, when it is losing, when its fighters are calm (aggression under 50), or on a 25% draw, and hunting animals never take one. A refused fighter stays on their feet.
  - Being held (`varif_core::captivity`). The player's fate after a lost fight is drawn first. If it is Capture, every companion who went down is taken too, and whoever fled is free; nobody takes a companion alone. Captors take coins, weapons and trade goods, never a story item. Robbers keep all but the weapons, and everything else comes back however it ends. The world keeps moving, and each day the player chooses one thing (`Command::Captive`): send to someone for ransom, try to escape at the odds shown, talk to the captor, or wait. A companion who got away frees the others on the third night, and everyone is let go by the tenth day. A ransom is owed (`World.debts`), and is paid back by talking to whoever paid it. In the command-line game the choices are numbered.
  - Taking captives (`varif_core::captives`). A fallen foe the player captures is on the person (`Person.captive`) and walks with the party, watched by one companion who watches nobody else, so without a free companion nobody can be taken. Only adults are. A captive never fights, trades or talks. On the way they can be let go (a small honoured tale, once for each place), taken in once they think well enough of the player, or killed (`Command::Captives`, `captives` in the command-line game). Killing one offends the Phionyx, so the first time only warns, as in a fight. It is murder, even a robber: that harming a bandit is no crime is for fights. In a talk (`Action::GiveUpCaptive`), a guard or a magistrate gives 1 silver for a robber and lets anyone else go, which makes the player the one who took them; one of their own faction pays 10 silver, or 2 gold for one of a Line, and is more hostile after it. They get away when the companion who watches them is lost, when the party is beaten or held, and one time in five on a night nobody keeps watch.
  - The dead (`varif_core::burial`). Whoever dies where the party is stays there with what they carried, for 30 days unless they have a story item (`World.bodies`). Each people has its custom: worshippers of Phionyx and Ilys are burned, Drake's buried or entombed, Khaska's kept in urns, and everyone else is buried, as is anyone whose Beyond is not known (`Character.worships`, empty unless the data says). `Command::TendDead` (`dead` in the command-line game) lays someone to rest, in 2 hours for a grave and 4 for a pyre, a tomb or an urn; a tomb takes rock, so not in a town. The right custom raises every companion by 3, or by 5 at dawn with a Kraiark in the party, which for a foe is also a small honoured tale. The wrong one, seen by anyone, makes their people more hostile. A wagon or a spare horse carries a body, and nothing else does; an urn weighs little. Their own people take back a body, and are less hostile by 5; a krypt of Khaska also takes an urn. Going on without a companion's body lowers every other companion by 10. Taking what someone carried offends the Grymsiere if the player did not kill them, and only warns the first time; a companion's things are free to take. Someone renowned (`Person.renowned`: Donold) gives the largest tale there is, feared if the player killed or left them, honoured if they are brought home. A story item is never buried: the player keeps it. Whoever is laid to rest leaves a mark (`World.marks`) that names them when the party passes. The dead are never goods, so no trade can show one.
  - Selling a captive (`varif_core::slaver`). Only in a talk with a slaver (`slaver: true` in their file; there is one, at the river road in Sthepenhall), one line for each captive they would take (`Action::SellCaptive`). It pays 5 silver, or 1 gold for one of a Line. It offends the Jhaspyr, so the first time only warns. Then every companion thinks 15 less of the player, and one who already thought little of them leaves that night. A feared tale starts, a county's or for one of a Line the whole Neck's. The captive's own people hold it as heavy as an assault. A sale is legal, so no county or town records it and no guard asks about it. Whoever is sold is a person still (`Person.sold`), nowhere to be met. For 10 days the slaver gives them back for twice the price (`Action::BuyBack`) and they go home free. After that they are out of reach, though not dead. Quests close as they do for the dead, and go on from the same stage if the person is back in time. Companions, anyone under 18 and Felydian are never taken. No pack, stall or list of goods ever shows a person.
  - Arrest and courts (`varif_core::law`). A town answers for the crimes done in it or its county. The guards at its gate stop a party whose player is wanted there, and nothing else happens until they are answered (`Command::AnswerGuards`): give yourself up for half the days, pay the blood price, turn back, or fight. Telling a guard or a magistrate inside the town halves the days or the price. Trespass is 2 silver or 1 day, theft 4 silver or 2, assault 8 silver or 4 and murder 2 gold or 10, higher by the victim's office and never over ten days. Paying or serving closes the crime for every faction that recorded it. The murder of the head of a faction takes a pardon: the law holds the player for it once, and it stays in the books. Escaping leaves the crimes open and adds another.
  - Perilous roads (`World.perilous_roads`). A choice at the start of a new game, off unless it is made. With it on, robbers, and guards who want the player, may kill those they beat, the player too: about one time in ten, and never what they mean to do. Off, neither ever does.
  - Vengeance (`varif_core::vengeance`). In an ordinary game the only people who may kill the player are those whose kin or lord the player murdered: the members of the victim's Line, and of any faction the victim was the head of. They usually take the player captive, but may kill, and it is the same for companions. "They mean to kill you." says so until the first round is played. Nobody who yields to them is killed, and the player can flee. When they opened the fight, `Command::PayBloodPrice` (`pay` in the command-line game, a button on the fight screen) pays them what the law asks for the murder before the first blow, which ends the fight and closes the crime for everyone. The murder of a head has no price and takes a pardon. Guards answer for the law instead, and robbers avenge nobody.
  - Robbers on the road (`varif_core::robbers`). Some of the days when something turns up on a road it is two to four robbers and not animals, more often after dark and where two regions meet. They ask first (`Command::AnswerRobbers`): pay a part of the party's coins, let them take everything they want, or fight. Each road has its own band. Beaten, it stays away for 100 days; paid, for 10.
  - Hard hits and going down leave lasting wounds, saved on the sheet. A wound lowers the most health the body can hold until it heals, a day off each midnight and one more for a night at an inn or a residence. Everyone still alive gets up after the fight with their wounds, at 1 health if they went down.
  - Spirits, rites and mounts (combat spec C7). The mahni (wraiths) and the whyndigo (a daemon kryptid) are species in `data/mobs/`, met through `MeetMobs` until their height, mist and hour spawn rule exists. Ordinary weapons pass through a wraith, and a spirit's reach drains resilience instead of health: at 0 resilience a fighter goes down, with no wound, and drained resilience stays drained after the fight until a night's rest restores it. A kryptid's body takes ordinary blows. Anyone can raise a ward (`Order::Ward`, spirits hit less often for this round and the next), or call the name of a companion beside them, who then holds the same ward (`Order::CallName`). Only someone who knows the litany can speak a rite at a spirit within Near (`Order::Rite`); a plan with a rite from anyone else is refused. The litany's words are in `data/rites.ron`. The odds are 40, plus 20 for knowing the spirit's name, 3 for each level of Yhlgori (the full 20 at level 6), a tenth of willpower and 10 for a holder of the Ecumenci's `kraiark` role, from 5 to 95 (`rites.rs`); a wrong one does nothing but start a haunt. A rite has two halves of three sub-steps each, so both can be tried in one round. The first correct one, the naming, binds the spirit to its speaker until the end of the next round: it can't leave the field and strikes only the speaker. A second correct one by the same speaker, the reversal, banishes it, whatever its health. The binding ends early if the speaker is no longer on their feet, and nobody else can finish it. A daemon answers only to a holder of the `kraiark` role, once its body is under a quarter of its health. The planner speaks rites too: a fighter it plans who knows the litany tries one at odds of 80 or better, and always finishes a naming they began. In the party that is only while the fight plays itself (`AutoResolve`); a companion the player is giving orders to waits for them. A Kraiark who knows the litany offers to teach it, with the name mahni, to a player they follow or hold at attitude 71 or more. A sheet says what a person knows in `litany` and `spirit_names`. A spirit sent back by a rite or brought down by a blow from someone wearing a spirit-bane item (`SpiritBane` effect) is banished and needs no fate; a kryptid body slain with an ordinary weapon leaves its spirit, for haunting (C8). Wraiths go for whoever has least resilience, fear rites and wards rather than weapons, and leave the fight by daylight. While the party travels on horseback, each member fights mounted: rider and horse are one unit that moves faster and holds its cell as a horse, a hit lands on either, and a horse can be killed (the rider is thrown, and the party goes on foot unless it owns a horse to spare), bolt or be led off (`Order::Dismount`). Each member's horse keeps its health, resilience and wounds between fights. On the Bevy fight screen, tapping a wraith speaks a rite at it and shows the odds and what is missing, or says that the litany is not known, and Ward and Dismount add those orders.
  - Haunting (combat spec C8). A spirit that is not eradicated haunts the player: when wraiths beat the party (`Haunt` is now a fate, the mahni's and whyndigo's default for the player and only ever a spirit's), when a rite at a spirit is performed wrongly, and when a kryptid body is slain with an ordinary weapon (the `Kill` fate). Each haunt is a record on the world (`World.haunts`) and takes a flat 10 off the player's maximum resilience, stacking to at most 30. A haunting spirit lies quiet until the player spends two nights in a row at a place at or above the mountain height (`Place.elevation`, in metres), when it attacks at the end of the second night, or until the party meets new wraiths, when it joins that fight. A spirit that comes back and is beaten without a rite goes quiet again and still haunts; one banished in a fight is eradicated and its haunt ends. There are two ways to end a haunt without a fight. A Kraiark who knows the litany, and is not in the party, offers to lift the oldest one for 1 silver and an evening (3 hours); it always works, and the choice shows only while the party can pay. In camp, anyone in the party who knows the litany can speak the rite over a spirit (`SpeakRite`, `rite` in the command-line game, a button with the speaker and the odds in the Bevy game), once a night for each spirit, a night running from noon to noon. The odds are the fight's, up to 100 rather than 95, and 20 worse for the player over themselves; a daemon still answers only to a Kraiark. A mistake wakes that spirit, which attacks at once. Hearing either teaches the player the litany. `LiftHaunt` the command ends a haunt outright, for the dev menu. A spirit that only withdraws, or a party that runs, starts no haunt.
  - The rite of initiation at Yhlgrym (`data/quests/yhlgrym-initiation.ron`). A betrothed pair at the inn in Sthepenhall, Elyssa Jhoryll and Keit Price, ask to walk to Yhlgrym with the party. With both of them there the player stands witness (Ecumenci +5). A player with the flag `pylgrym-betrothed`, which no story sets yet, swears instead: a light wound for three days, Ecumenci +10 and the flag `pylgrym-sworn`. Five feast nights follow, and the third teaches the litany. Forswearing puts the Ecumenci at 0 and sets `pylgrym-anathema`. The top of the quest file says what happens when someone the rite needs dies.
  - Warded camps. Roaming wraiths stay out of a camp where someone keeps watch by every fire (`SetJob`, or `SetWatch` for a single watcher; `evening` and `watch` in the command-line game) and out of one within half a league of a leaguestone, which needs no watcher and no fire. The watcher recovers no fatigue that night. The watch goes on every night until the camp is packed up; a night without wood has no fire, so the watcher sleeps and nothing is kept out. A haunting spirit still comes, but the party starts that fight with a ward on everyone. Leaguestones are listed on their road in `roads.ron` (`leaguestones: [(at: 2.18)]`, in leagues from the road's `from`). There is one, 2.18 leagues from Yhlgrym on the Atzhaim road, halfway to the fork of the high road, and two more stand on the peaks the high road crosses (`leaguestones.ron`). A line on the screen says when the party reaches or passes one on its road.
- **People are where their schedules say.** An NPC's whereabouts are a repeating cycle of spans. When a span changes, they walk across the town to their new site, or travel the road to the next place.

## Generating NPCs

`cargo run -- gen-npcs --place <key>` makes a batch of NPCs who live at a place and prints them as people files; `--help` lists every option (region, count, seed, tongues, standing, sex, age, blood, Akstada, faction, role, attitude and more). The same seed and options make the same batch while the same people are in the game, and a batch of 5 is the first 5 of a batch of 20. `--out data/people` writes one file per NPC where the game reads people; it never overwrites a file.

No new person takes the key or full name of someone in the cast, `data/people` or the `--out` folder, so a second batch with the same seed makes different people. When every name that fits someone is taken, that NPC is left out and the report says how many were. The editor's People mode has the same generator behind **Generate…**: choose a place, a number and a seed, preview, untick anyone you don't want, and save.

- Names, Lines and dialogue come from `data/gen/npcs.ron`. Line members are a given name and their Line (Erynalda Plukur), addressed Nivaer or Nivisi, or Hylvaer or Hylvisi when married. Commoners are a given name alone, with their role as title and a trade by-name kept apart from the name.
- No generated name repeats one already in the batch, the cast, the people files, the reserved canon names or the held-back names. When a pool runs out, the run says so and each repeat is flagged `DUPLICATE NAME` in its file.
- In a place with sites, each NPC goes to a site that suits their role (an innkeeper to the inn), since the game refuses anyone in such a place without a site.
- A role is drawn only where the place has a site for it (`sites` by kind, `site_keys` by key), and repeats in a batch only once every other role has been given out. A commoner no role suits is left out, and the run says how many were. Roles marked `only_if_asked` (guard, merchant, stablehand) need something set up by hand, so only `--role` makes them.
- Everyone's first topic is about their trade, or their Line, when a line for it exists. A dialogue line can be kept to one town with `when: (place: ["falls"])`.
- Each file starts with a comment saying how the NPC was made and which statuses (Source, Verify, Placeholder...) went into them.
- The generator keeps its own random stream and never touches the world's, so making a batch cannot change a save. `check-data` checks the data file against the world.

## Placeholders to replace

These are marked `ASSUMPTION` or `PLACEHOLDER` in the code and data:

- **Travel paces.** Road lengths are counted in walk-minutes, 60 to the league.
  - On foot: a league an hour on a road, 2/3 of that on open ground and 1/2 on rough ground. Casimir set these.
  - On horseback: 2 on a road, 1.5 on open ground and 2/3 on rough ground.
  - By caravan: 1.25 on a road, 1/2 on open ground and 1/4 on rough ground.
  - Riding takes a horse for each member, and a caravan of the party's own a wagon and two oxen. It drives as many wagons as it has pairs of oxen, and leaves the rest standing. Stables in Maphlamar, Sthepenhall and Yhlgrym sell all three. The dev menu can set any mode.
  - Neither horse, ox nor wagon can pass the cliff at the falls. There are stables above and below it. Goods beyond 40 a person go by pulley, a copper for each 100 weight.
- **Fatigue,** by the game minute.
  - On foot it is half a point an hour, and on horseback or by caravan a quarter.
  - Those are times 100% on a road, 150% on open ground and 200% on rough ground.
  - A night in camp recovers 5 points, none for whoever keeps the night watch, half for a scout, and a night at an inn or a residence recovers 15. Where some lack a tent, up to half of the 5 is lost. What runs short is shared out: food for half the company costs everyone half of what no food does. An inn feeds those it has beds for; the rest eat from the stores.
  - A rough halt recovers half of that, with no fire. Hunger never takes the last point, so nobody is stuck where they lie.
- **Time spent.** Pitching camp takes an hour, a night's rest eight, and packing up an hour. A wait is from 1 to 24 hours. A travel order or a wait that would pass a road encounter stops there.
- **In town.**
  - The party and NPCs walk 40 cells a game minute.
  - People saunter 20 cells a minute while they idle, at most 4 cells from the place their schedule names, and pick a new idle every 45 seconds.
  - Someone within 2 cells, counting a diagonal as one, is near enough to talk to, as is anyone idling round a site that close.
  - The town grids for Sthepenhall and Yhlgrym in `data/world/towns.ron` are placeholders until the real layouts.
- **Crossings.** A damaged crossing takes walkers only. An NPC with no open way waits where they are. Tolls and extra minutes are stored but not yet charged.
- **NPC generator data.** In `data/gen/npcs.ron`, the given names are Casimir's `Decided` lists; the roles, their site kinds and most dialogue lines are `Placeholder` or `Assumption`.
- **Height and biome maps.** `data/world/maps/height.png` is Casimir's 1 Jan 2027 sculpt of the whole world with the full finer-pass and ranges delta (4x, 11,080 x 9,264). The highest painted point is 40,000 feet (12,192 m); `white_metres` is 23,568 because the sculpt's highest pixel is 33,902 of 65,535, not white. `biome.png` is Iyve's temporary full-world biome map v2 (30 Dec 2026) until Casimir paints the real one. Importing a later export is in [`data/world/maps/README.md`](data/world/maps/README.md). `cargo run -- placeholder-maps` still writes the old slice-route shapes for that generator's tests; do not run it on `data/world/maps`.
- **Road shapes.** The slice's three roads, and 30 more, are traced from the roads drawn on `umbara_roads_only.png` by `cargo run -- road-shapes` (with `--set-leagues`, each traced road's leagues become its drawn length) (see `crates/varif-core/src/road_shape.rs`): a pixel darker than 95 is a road, a trace more than 10% off the drawn road is not written, and `check-data` warns when a shape and its `leagues` are more than 25% apart. A road drawn by hand in the World view has its nodes and its line in world cells (`nodes` and `line`), runs along that line, and is left alone by `road-shapes` (`crates/varif-core/src/road_path.rs`). `road-shapes draft` drafts on the height and biome maps instead, with a minute's extra cost for every 5 m climbed.
- **Generated ground.** `generate_chunk` blends the height map between pixel centres and adds seeded relief of up to 3 steps on a 64-cell lattice and 1 step on a 16-cell lattice; biome borders wander up to 24 cells (on a 32-cell lattice) and dither up to 4 cells. One step between next-door cells is a ramp, more is a cliff. Until a river and lake layer exists, only ground painted at or below sea level is water. All of these are `ASSUMPTION`s to retune on the real sculpt.
- **Road cells.** Each shaped road is laid one cell wide (every cell its line touches), from the town gate it comes in by where the place has a town grid, otherwise from the middle of the place's map cell (the falls and Atzhaim for now). Road cells more than a step apart become stairs; road cells on water become bridges, the default crossing. A road leaves a town's gate straight out for 9 cells, through the town's apron, before it turns toward its shape.
- **Town stamps.** A town stands on the world's own ground (`stamp: Ground`) and has no heights of its own. The heights of the towns were moved into the terrain edits (`data/world/edits/heights/`), so the terrain brush shapes them. `towns.ron` keeps a copy of the ground's heights for the town walk, counted from `base`; the editor takes it again at each save, and `check-data` says so if the two differ. `cargo run -- town-ground` moves a grid that still has its own heights into the terrain, and takes every copy again. The heights fit the seed in `start.ron`, so changing that seed means looking at the towns again. The two older ways still work. Terraced (the default when `stamp` is left out): a flat base at the middle (median) height of the ground under the footprint, and an 8-cell apron that grades back to the ground a step a cell, with a retaining wall where the drop is more than 8 steps. Draped (`stamp: Draped`): each cell's height is relative to the ground under it. Town heights have no 0 to 7 cap: a height row of digits gives 0 to 9 a cell, and a row with spaces gives any whole number a cell (`"0 12 -3"`). `check-data` reruns the gate check on the generated ground of the game's seed, and for terraced and draped grids of seeds 0, 1 and 192. The seeds, the base rule and the apron width are `ASSUMPTION`s.
- **Scatter.** `data/world/maps/scatter.ron` lists the props (tufts, dry grass, small stones and small bushes walk through; stumps, cairns, boulders and dense bushes block) and the canon plants of each biome (trees block, flowers and low plants walk through), with their densities per thousand cells. A rule may keep to a band of height (`from_metres`, `below_metres`), as Shentzlia's valley floor, conifers and bare hyls do. A biome with no canon plants gets nothing. Where `overlay.png` lays farmland or marsh, the overlay's own list grows instead: a field at a time of corn, cotton, vines or orchard. Each rule puts at most one prop in each tile of its spacing, in the first two thirds of the tile, so props never clump. No prop lands on a road, on water, or in a town's footprint or apron. Every density is a `PLACEHOLDER`. The 3D view draws each prop as a placeholder shape (`view3d/plants.rs`), and flowers and blossom show in spring only.
- **Leaguestones:** reading one takes level 3 in its tongue, it stands 3 to 6 cells from the middle of its road, and its shape and runes are drawn in code.
- **Gathering:** which plants feed people, and every amount and season in `data/gather.ron`; the meat on each animal (`meat` in `data/mobs/`); and how far apart springs lie. Springs stand in for the rivers and lakes the maps do not have yet, and there are none in the desert.
- **Town fill.** In a town grid's walkable layer, `+` marks a lot for the town kit; `.` and `#` stay as painted. Lots fill with a street grid (streets 2 cells wide every 10 to 14 cells), then the streets that join every site, and every piece of street, to a gate across the fewest lots, keeping to the height rule; the other lots become houses, cut into house lots about 4 cells square. The fill's seed comes from the place key, so a town is the same in every game. Street width, spacing and lot size are `ASSUMPTION`s.
- **Wildlife:** the size and share of every herd (`herd` in `data/mobs/`, `herds` and `game_chance` in `data/encounters/`), how far apart herds are and how they wander (`varif-core/src/herds.rs`), the shapes, sizes, paces and shyness of the animals, and the flocks of birds, their numbers, heights and hours (`view3d/fauna/`).
- **Distances and encounter chances:** see `data/world/roads.ron`. The slice uses 45 leagues for falls–Sthepenhall, 23 for falls–Yhlgrym and 78 for Yhlgrym–Atzhaim. Moving Yhlgrym transferred eight leagues along the trace, keeping the original 101 travel leagues from the falls to Atzhaim (the combined map trace measures 105.06).
- **Start date:** 1 Jhuze 192 zdy.
- **The cast:**
  - The player, "The Pylgrym": age 20, red blood, Shentzi, born under the Pylgrym, speaking Shentz and Maphlian, with a pack of starting supplies and sample items.
  - Template followers and Yhlgrym's townspeople in `data/world/cast.ron`, plus Donold Audsen, Maikah Umbryhelm and the four new faction heads in `data/people/`.
- **Skills:** each level gives one point, and a point one rank (of five) in Blade, Spear, Bow, Brawl, Riding, Wayfaring, Tending or Rites. Rank 4 opens at level 10 and rank 5 at level 20. Companions choose theirs after a night's sleep, by their background. A weapon's `class` says which skill it uses.
- **Weapons:** daggers, swords, sabers, spears, pikes, axes, short bows, long bows and clubs in `data/trade.ron`, each crude, common, fine and masterwork, with the trail staff, the trail knife and Niaviopti (mythic, in the dev menu and nowhere in the world yet): their damage, bonus to hit, weight, price and how many hits they last, how many each stall has, and who carries them in `data/arms.ron`. A worn-out weapon does half its damage, and nothing mends one yet. Arrows are not counted.
- **Tongues:** a tongue on a sheet is held at level 6. The player learns others in hundredths: 2 for an evening in camp with a companion fluent in it, 5 for a day at a nedia that teaches it (`tongues` in `places.ron`), 1 for the first talk of the day with a speaker, and one lesson a day. Aphlian and Maphlian each give half the other's level, up to 3. Nothing gives level 7 yet.
- **Deeds and levels:** levels cost 3 deeds each up to 5, then 5 each up to 30. A deed is a quest ended (a main quest counts twice), a temple city reached, a kind of foe come through a fight with, a kind of spirit banished, or a tongue studied up to level 3 or level 6, each counted once. A kind of foe is a species, or for a person how they fight: bandit, guard or brawler. A level is taken after a night's sleep.
- **Real-time combat numbers:** every number in `data/combat.ron`, and those of how the others think, in `combat/live/mind.rs`.
- **Combat numbers:** range bands (Engaged to 1 cell, Near to 4, Far to 10), a base 60% to hit within 5% to 95%, +2 a level up to 6 then +1 every second level, a defend worth 20, 1 off per 5 fatigue under 50, armour plus a twentieth of fortitude off each hit (at least 1 on a hit), fists at 1 to 4, attacks of 2 sub-steps (3 heavy, costing 5 fatigue), move speeds of 12, 16 or 20 sixteenths of a cell a sub-step by vitality, a 12 by 9 open field as every fight's scene with a way out on each side's edge, and at most 600 rounds per `AutoResolve`.
- **Deaths:** ten days before a dead head of a faction is followed by the heir, or the seat stands empty, and a companion lost in the player's company weighing a quarter of a murder with their Line; also the journal's words for a death. Nobody can kill a person marked `essential` in their file, which is Felydian alone.
- **Being held:** ten days at most and a free companion's rescue on the third night; escape odds of 30 in 100, 15 more for each companion held too and 20 for one outside, never over 95, tried at 22 and costing a light wound; a ransom of 200 copper for each level and 200 over, with at least 2 hours for a messenger there and back; 5 attitude for a day's talk, and a captor other than the law letting the party go at 60; a captor's seat only when a rider reaches it within 48 hours; and every word of it.
- **Captives:** attitude up 5 for each night kept and 15 for being let go, and 50 to join; the county 2 less hostile for a robber handed over; a captive's people 5 more hostile after a ransom; and every word of it.
- **The dead:** 2 more hostile for the wrong custom; a body weighs 80 and an urn 5; the shapes and colours of bodies and marks in the 3D view; and every word of it.
- **What companions care about:** the acts in `cares.rs`, and the lists in the files of Donold, Maikah, Lukrun, Ythinyx, Bleyk and Kraiark Jhonnohj: 5 for most things, 10 for something grave. A talk says the ones no rule can see with `Show(LaughedAtThem)` and the like.
- **Fireside talks:** every word of the four in `data/camp/`, and the numbers in `talks.rs`: news stays fresh for three days, near a town is half a day on foot, and the moon counts as full for two days either side.
- **Ythinyx, Bleyk and Lukrun:** every word of their trees in `data/people/`, where they wait, their sheets, and the 15 that Bleyk's company costs with the Ecumenci the first time he joins (`shunned_by`). Lukrun loses the flags in his `forgets` each time he sleeps. Someone bound for a place that is not on the map has `follows_for: FarRoad(to: "Aldyngrad")`, or `FarRoad(to: None)` when they won't say where.
- **The evening's work:** a cooked meal gives everyone 2 spirits, tending takes half a day off a wound, a scout loses half the night's rest, and the watch takes one person for each fire.
- **Staying and leaving:** spirits start at 60; a night with no food or no water costs 10 each, no fire 5, no tent 3, a lost fight 8, a missed payday 15 and a death 15; a full night gives 4, a bed 8 and a victory 5. A bond halves hunger and thirst. They ask to leave under 20 spirits, or named ones under 30 regard. A wage is 1 silver a week for a hand and 2 for a fighter. Renown gives way after 40 quiet days, a feared tale or 3 defeats in a row, and their own road at its end or two days' walk back from it. A promise buys 10 days and any other answer 5; a warning is forgotten after 50. Who comes back does so after 10 days at least. Also who came for what, and every word of it.
- **Selling a captive:** the slaver, Korvin, and where he waits; a companion under 40 attitude leaving; and every word of it.
- **The law:** the player is wanted at a felt severity of 4 in all; escaping weighs 4, halves in 14 days and costs 4 silver or 2 days; the twelve guards at the gates of Sthepenhall, the Falls, Yhlgrym and Atzhaim, whose names are generated; Yhlgrym's guards serving Yhlvyn County; and every word of it.
- **Vengeance:** 15 in 100 to be killed by someone avenging a murder; and the words about the blood price.
- **Robbers:** all of `data/encounters/robbers.ron` but the size of a band and the 100 days, and every word of it.
- **Fates and wounds numbers:** a wound from any single hit of 25 or more (light), 40 (serious) or 60 (grave), and a serious one for going down; 5, 15 and 30 off the most health the body can hold (never below 10); 3, 10 and 30 days to heal at 100 resilience, fewer above it (200 halves them), never under a day; a drawn fate keeps the default 70 times in 100.
- **Spirit and mount numbers (C7):** a ward worth 20 against spirits for 2 rounds, rites of 3 sub-steps reaching Near that land correctly 40% of the time plus the level bonus and a fifth of willpower and take 15 to 30, a twentieth of willpower off each drain, wards and dismounts of 2 and 1 sub-steps, half of the hits on a mounted unit landing on the horse, a horse of 120 health moving 4 faster than its 20, daylight from 6 to 18, every horse the one breed given to anyone who rides into a fight without one, and drained resilience coming back by 5 a night beside a camp fire and 15 a night in a bed.
- **Haunting numbers (C8):** 10 off maximum resilience a haunt, capped at 30, a mountain height of 1000 metres with no place given one yet, the night counted at midnight wherever the party is then (on a road, the nearer end), one haunt for a defeat however many wraiths won (the winning side's leader, or its first spirit), a spirit that comes back joining as a fresh fighter at full strength, a haunting spirit brought down by an ordinary weapon going quiet with no fate, and `LiftHaunt` always working.
- **The rite at Yhlgrym:** the feasts ending at 22:00, and two days away ending them.
- **Warded camp numbers:** a leaguestone reaching half a league, the stone standing 2.18 leagues north of Yhlgrym, and a fire glowing for an hour after the night it was lit for.
- **Enemy planner numbers:** the archetypes are in `data/ai/archetypes.ron` and the difficulty dials (Easy, Normal and Hard; fights use Normal) in `data/ai/difficulty.ron`, both built into the program, so a change needs a rebuild; a fight keeps its own copy, so a save plays the same after they change. A leader on its feet gives +10 morale and its fall -25; a shaken side rolls at (100 - morale) / 2 percent; half the Normal dials' yield rolls succeed. Scenario weights of 25 hold, 50 close, 25 step back (an archer 25, 25, 50; someone engaged 50, 25, 25), half replaced by the last 2 rounds' habit; a step back of 2 sub-steps; 25% of a plan's score from its worst scenario; 5% keyed jitter; focus discipline 70 and an overkill cutoff of 130%; at most 24 candidates; risk counted 3, 2, 1.5 or 1 times by health band; morale shocks of -5 a hit taken, -10 a health band lost, -8 an ally down, +8 an opponent down, -10 per extra opponent (up to 3); after 5 rounds in a row with nobody hurt, -5 a round for everyone who holds no post; a break chance of 25% at the break value plus 4% a point below it; break values of 25 (Brawler), 30 (Raider), 15 (Guard), 20 (Beast and Pack hunter); a Raider runs below 20% health and a Beast below 50%; with prediction off (the first stage's scripts) a Brawler opens heavy with 40 fatigue or more; a Guard's leash is 4 cells and an Anchor's 2; +15 morale on rallying.
- **Starting hostility and attitude:** the numbers in `data/factions.ron`. An NPC's attitude starts at 50. Both can change, and a save keeps the change.
- **The Bevy game's look and pacing.** These are all placeholders:
  - the canvas sizes, the colours and figures;
  - the HUD and dialogue layout;
  - a walk on screen at 6 cells a second;
  - a quarter of a real second of playback per game hour on the road;
  - at most 8 hours per travel order.

## Adding to it

A new rule usually means four small changes:
- a `Command` variant;
- the `Event`s it produces;
- a function on `World` that `apply` calls;
- a test in `crates/varif-core/tests`.

The Bevy game then sends the command as a `GameCommand` and reacts to the events. It never changes the world itself.
