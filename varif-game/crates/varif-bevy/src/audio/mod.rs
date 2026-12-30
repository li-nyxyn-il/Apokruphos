//! Music, ambience and effects for the Bevy view.
//!
//! Tracks come from `data/render/audio.ron`. Four logical buses (`Master`,
//! `Music`, `Ambience`, `Sfx`) mix with a perceptual curve. The file also
//! says which music goes with which situation ([`situations`]): the title,
//! the road, a clear night, snow. When the situation changes and has
//! settled, the old track fades out over `crossfade_secs` and the new starts.
//!
//! Headless tests and machines with no audio device never panic: playback
//! is skipped when Bevy's audio assets are not there, and a missing device
//! is only a warning from Bevy itself.

mod bus;
mod looping;
mod music;
mod situation;

use bevy::audio::{
    AddAudioSource, AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, PlaybackSettings,
    Volume,
};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{parse_audio, AudioConfig, AUDIO_FILE};

use crate::game::title::TitleAct;
use crate::game::{GameSet, GameWorld, Mode};
use crate::render::closing::ClosingPanel;
use crate::render::fight::FightScreen;
use crate::settings::Settings;

pub use bus::{bus_volume, perceptual, Bus};
pub use looping::LoopingTrack;
pub use music::{MusicChoice, MusicFade, MusicPhase};
pub use situation::{mode_key, situations, title_key, Scene};

/// The built-in audio file, so desktop and web read the same data.
pub const AUDIO_RON: &str = include_str!("../../../../data/render/audio.ron");

/// The parsed [`AudioConfig`]. A file that cannot be read leaves this empty
/// of tracks, and the game stays silent.
#[derive(Resource, Clone, Debug)]
pub struct LoadedAudio(pub AudioConfig);

impl Default for LoadedAudio {
    fn default() -> Self {
        LoadedAudio(parse_audio(AUDIO_RON).unwrap_or_else(|error| {
            warn!("{AUDIO_FILE}: {error}");
            AudioConfig {
                format: varif_core::AUDIO_FORMAT,
                crossfade_secs: 1.5,
                settle_secs: 5.0,
                tracks: Default::default(),
                modes: Default::default(),
            }
        }))
    }
}

/// The music fade the mixer follows.
#[derive(Resource, Clone, Debug, Default)]
pub struct MusicPlayback(pub MusicFade);

/// How often the situation is looked at again, in seconds. A change of mode
/// or of [`Scene`] is seen at once.
const LOOK_SECS: f32 = 0.5;

/// Whether playback may start. Desktop starts allowed; the browser waits
/// for the first pointer or key, because of autoplay rules.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackAllowed(pub bool);

impl Default for PlaybackAllowed {
    fn default() -> Self {
        PlaybackAllowed(!cfg!(target_arch = "wasm32"))
    }
}

/// A playing music voice.
#[derive(Component)]
pub struct MusicVoice {
    pub track: String,
    pub gain: f32,
    pub bus: Bus,
}

/// A voice whose file is still being read.
#[derive(Component)]
struct Reading {
    file: Handle<AudioSource>,
    looping: bool,
}

/// The game's audio: buses, music, and live volume from settings.
pub struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        if app.is_plugin_added::<bevy::audio::AudioPlugin>() {
            app.add_audio_source::<LoopingTrack>();
        }
        app.init_resource::<LoadedAudio>()
            .init_resource::<MusicPlayback>()
            .init_resource::<PlaybackAllowed>()
            .init_resource::<Settings>()
            .add_systems(
                Update,
                (
                    allow_playback_after_gesture,
                    follow_situation,
                    tick_music_fade,
                    sync_music_voice,
                    start_read_voices,
                    apply_sink_volumes,
                )
                    .chain()
                    .in_set(GameSet::Presentation),
            );
    }
}

/// On the web, the first pointer or key unlocks playback.
fn allow_playback_after_gesture(
    mut allowed: ResMut<PlaybackAllowed>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    touches: Option<Res<Touches>>,
) {
    if allowed.0 {
        return;
    }
    let keyed = keys.is_some_and(|keys| keys.get_just_pressed().next().is_some());
    let clicked = mouse.is_some_and(|mouse| mouse.get_just_pressed().next().is_some());
    let tapped = touches.is_some_and(|touches| touches.any_just_pressed());
    if keyed || clicked || tapped {
        allowed.0 = true;
    }
}

/// What [`follow_situation`] remembers between frames.
#[derive(Default)]
struct Listening {
    choice: MusicChoice,
    /// The track for the situation when it was last looked at.
    wanted: Option<String>,
    /// The mode and scene then, and the seconds since.
    last: Option<(Mode, Option<Scene>, f32)>,
}

/// What tells a [`Scene`] is on, and which act's title is.
#[derive(SystemParam)]
struct Scenes<'w, 's> {
    closing: Query<'w, 's, (), With<ClosingPanel>>,
    fight: Option<Res<'w, FightScreen>>,
    act: Option<Res<'w, TitleAct>>,
}

impl Scenes<'_, '_> {
    /// The scene now. The field stays up while a fight's last round plays,
    /// after the rules are done with it.
    fn now(&self, world: Option<&GameWorld>) -> Option<Scene> {
        if !self.closing.is_empty() {
            return Some(Scene::Closing);
        }
        let fighting = world.is_some_and(|world| world.0.fight.is_some())
            || self
                .fight
                .as_ref()
                .is_some_and(|fight| fight.board.is_some());
        fighting.then_some(Scene::Fight)
    }
}

/// Picks the track for where the party is from the audio file.
fn follow_situation(
    mode: Option<Res<State<Mode>>>,
    world: Option<Res<GameWorld>>,
    scenes: Scenes,
    audio: Res<LoadedAudio>,
    time: Res<Time>,
    mut playback: ResMut<MusicPlayback>,
    mut listening: Local<Listening>,
) {
    let Some(mode) = mode else {
        return;
    };
    let Listening {
        choice,
        wanted,
        last,
    } = &mut *listening;
    let mode = *mode.get();
    let scene = scenes.now(world.as_deref());
    let dt = time.delta_secs();
    let since = last
        .filter(|&(was, then, _)| (was, then) == (mode, scene))
        .map(|(.., since)| since + dt);
    if since.is_none_or(|since| since >= LOOK_SECS) {
        let mut now = situations(mode, world.as_deref().map(|world| &world.0), scene);
        if let (Mode::Title, Some(act)) = (mode, &scenes.act) {
            now.insert(0, title_key(act.0));
        }
        *wanted = audio.0.first_track(&now).map(str::to_string);
        *last = Some((mode, scene, 0.0));
    } else {
        *last = since.map(|since| (mode, scene, since));
    }
    let in_world = scene.is_none() && !matches!(mode, Mode::Title | Mode::Editor);
    let settled = choice.settle(wanted.as_deref(), in_world, dt, audio.0.settle_secs);
    playback.0.want(settled);
}

/// Fades music that is leaving.
fn tick_music_fade(time: Res<Time>, audio: Res<LoadedAudio>, mut playback: ResMut<MusicPlayback>) {
    playback.0.tick(time.delta_secs(), audio.0.crossfade_secs);
}

/// What [`sync_music_voice`] reads besides commands.
#[derive(SystemParam)]
struct MusicSync<'w, 's> {
    allowed: Res<'w, PlaybackAllowed>,
    audio: Res<'w, LoadedAudio>,
    playback: Res<'w, MusicPlayback>,
    asset_server: Option<Res<'w, AssetServer>>,
    sources: Option<Res<'w, Assets<AudioSource>>>,
    voices: Query<'w, 's, (Entity, &'static MusicVoice)>,
}

/// Starts the wanted track, and despawns a voice that has gone silent.
fn sync_music_voice(mut commands: Commands, sync: MusicSync) {
    let playing: Vec<(Entity, &MusicVoice)> = sync.voices.iter().collect();
    match sync.playback.0.phase {
        MusicPhase::Silent => {
            for (entity, _) in playing {
                commands.entity(entity).despawn();
            }
        }
        MusicPhase::Playing | MusicPhase::FadingOut => {
            let Some(track_key) = sync.playback.0.track.as_deref() else {
                return;
            };
            let already = playing.iter().any(|(_, voice)| voice.track == track_key);
            if already {
                for (entity, voice) in playing {
                    if voice.track != track_key {
                        commands.entity(entity).despawn();
                    }
                }
                return;
            }
            for (entity, _) in playing {
                commands.entity(entity).despawn();
            }
            if !sync.allowed.0 {
                return;
            }
            let (Some(asset_server), Some(_)) = (&sync.asset_server, &sync.sources) else {
                return;
            };
            let Some(track) = sync.audio.0.track(track_key) else {
                return;
            };
            let bus = Bus::of_track(track.bus);
            commands.spawn((
                Reading {
                    file: asset_server.load(&track.path),
                    looping: track.looping,
                },
                MusicVoice {
                    track: track_key.to_string(),
                    gain: track.gain,
                    bus,
                },
                Name::new(format!("Music {track_key}")),
            ));
        }
    }
}

/// Plays a voice once its file has been read.
fn start_read_voices(
    mut commands: Commands,
    settings: Res<Settings>,
    playback: Res<MusicPlayback>,
    files: Option<Res<Assets<AudioSource>>>,
    loops: Option<ResMut<Assets<LoopingTrack>>>,
    reading: Query<(Entity, &MusicVoice, &Reading)>,
) {
    let (Some(files), Some(mut loops)) = (files, loops) else {
        return;
    };
    for (entity, voice, wait) in &reading {
        let Some(file) = files.get(&wait.file) else {
            continue;
        };
        let volume = bus_volume(&settings.audio(), voice.bus, voice.gain, playback.0.alpha);
        // A loop is one sound without an end, so it too is played once.
        let play = PlaybackSettings::ONCE.with_volume(Volume::Linear(volume));
        let mut voice = commands.entity(entity);
        voice.remove::<Reading>().insert(play);
        if wait.looping {
            voice.insert(AudioPlayer(loops.add(LoopingTrack(file.clone()))));
        } else {
            voice.insert(AudioPlayer(wait.file.clone()));
        }
    }
}

/// Live volume: settings, mute and fade all reach the sink.
fn apply_sink_volumes(
    settings: Res<Settings>,
    playback: Res<MusicPlayback>,
    mut voices: Query<(&MusicVoice, &mut AudioSink)>,
) {
    for (voice, mut sink) in &mut voices {
        let volume = bus_volume(&settings.audio(), voice.bus, voice.gain, playback.0.alpha);
        sink.set_volume(Volume::Linear(volume));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

    fn audio_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, AudioPlugin))
            .init_state::<Mode>()
            .add_sub_state::<crate::game::title::TitleScreen>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                250,
            )));
        app.update();
        app
    }

    fn phase(app: &App) -> MusicPhase {
        app.world().resource::<MusicPlayback>().0.phase
    }

    fn track(app: &App) -> Option<String> {
        app.world().resource::<MusicPlayback>().0.track.clone()
    }

    /// Title starts the main theme, character creation keeps it, and leaving
    /// Title fades it out before the road's music starts. Headless, with no
    /// audio device and no sinks.
    #[test]
    fn title_music_survives_create_and_gives_way_to_the_road() {
        let mut app = audio_app();
        assert_eq!(*app.world().resource::<State<Mode>>().get(), Mode::Title);
        assert_eq!(phase(&app), MusicPhase::Playing);
        assert_eq!(track(&app).as_deref(), Some("main_theme"));

        app.world_mut()
            .resource_mut::<NextState<crate::game::title::TitleScreen>>()
            .set(crate::game::title::TitleScreen::Create);
        app.update();
        app.update();
        assert_eq!(phase(&app), MusicPhase::Playing);
        assert_eq!(track(&app).as_deref(), Some("main_theme"));

        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        app.update();
        app.update();
        assert_eq!(phase(&app), MusicPhase::FadingOut);
        assert_eq!(track(&app).as_deref(), Some("main_theme"));

        // 1.5 s of fade at 250 ms a frame: six more frames after the leave.
        for _ in 0..8 {
            app.update();
        }
        assert_eq!(phase(&app), MusicPhase::Playing);
        assert_eq!(track(&app).as_deref(), Some("the_wilderness_is_no_home"));
    }

    #[test]
    fn each_act_has_its_own_title_song() {
        let songs = ["main_theme", "in_memory_of_who", "darkest_sun"];
        for (act, song) in (1..).zip(songs) {
            let mut app = audio_app();
            app.insert_resource(TitleAct(act));
            // Long enough to look again and for the first act's to fade.
            for _ in 0..12 {
                app.update();
            }
            assert_eq!(track(&app).as_deref(), Some(song), "act {act}");
        }
    }

    #[test]
    fn editor_mode_is_silent_after_the_title() {
        let mut app = audio_app();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Editor);
        app.update();
        app.update();
        assert_eq!(phase(&app), MusicPhase::FadingOut);
        for _ in 0..8 {
            app.update();
        }
        assert_eq!(phase(&app), MusicPhase::Silent);
        assert_eq!(track(&app), None);
    }

    /// A fight's music takes over as soon as the last has faded, with no
    /// wait for it to settle, and gives way as soon when the field is gone.
    #[test]
    fn a_fight_takes_over_the_music_and_gives_it_back() {
        let mut app = audio_app();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        let settle = |app: &mut App| {
            for _ in 0..10 {
                app.update();
            }
            track(app)
        };
        let road = Some("the_wilderness_is_no_home");
        assert_eq!(settle(&mut app).as_deref(), road);

        app.insert_resource(FightScreen {
            board: Some(Default::default()),
            ..Default::default()
        });
        assert_eq!(settle(&mut app).as_deref(), Some("darkest_sun"));

        app.world_mut().resource_mut::<FightScreen>().board = None;
        assert_eq!(settle(&mut app).as_deref(), road);
    }
}
