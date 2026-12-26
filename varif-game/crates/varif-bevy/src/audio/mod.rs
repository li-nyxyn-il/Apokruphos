//! Music, ambience and effects for the Bevy view.
//!
//! Tracks come from `data/render/audio.ron`. Four logical buses (`Master`,
//! `Music`, `Ambience`, `Sfx`) mix with a perceptual curve. The title screen
//! plays `"main_theme"` for as long as [`Mode::Title`] lasts. Leaving that
//! mode fades the music out over `crossfade_secs`.
//!
//! Headless tests and machines with no audio device never panic: playback
//! is skipped when Bevy's audio assets are not there, and a missing device
//! is only a warning from Bevy itself.

mod bus;
mod music;

use bevy::audio::{
    AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, PlaybackSettings, Volume,
};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{parse_audio, AudioConfig, AUDIO_FILE};

use crate::game::{GameSet, Mode};
use crate::settings::Settings;

pub use bus::{bus_volume, perceptual, Bus};
pub use music::{MusicFade, MusicPhase};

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
                tracks: Default::default(),
                modes: Default::default(),
            }
        }))
    }
}

/// The music fade the mixer follows.
#[derive(Resource, Clone, Debug, Default)]
pub struct MusicPlayback(pub MusicFade);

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

/// The game's audio: buses, title music, and live volume from settings.
pub struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LoadedAudio>()
            .init_resource::<MusicPlayback>()
            .init_resource::<PlaybackAllowed>()
            .init_resource::<Settings>()
            .add_systems(
                Update,
                (
                    allow_playback_after_gesture,
                    follow_mode_music,
                    tick_music_fade,
                    sync_music_voice,
                    apply_sink_volumes,
                )
                    .chain()
                    .in_set(GameSet::Presentation),
            );
    }
}

/// The name of `mode` in `audio.ron`.
pub fn mode_key(mode: Mode) -> &'static str {
    match mode {
        Mode::Title => "Title",
        Mode::Strategic => "Strategic",
        Mode::Place => "Place",
        Mode::Camp => "Camp",
        Mode::Editor => "Editor",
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

/// Title (and later, other modes) pick a track from the audio file.
fn follow_mode_music(
    mode: Option<Res<State<Mode>>>,
    audio: Res<LoadedAudio>,
    mut playback: ResMut<MusicPlayback>,
) {
    let Some(mode) = mode else {
        return;
    };
    let wanted = audio.0.track_for_mode(mode_key(*mode.get()));
    playback.0.want(wanted);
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
    settings: Res<'w, Settings>,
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
            let volume = bus_volume(
                &sync.settings.audio(),
                bus,
                track.gain,
                sync.playback.0.alpha,
            );
            let mut play = if track.looping {
                PlaybackSettings::LOOP
            } else {
                PlaybackSettings::ONCE
            };
            play = play.with_volume(Volume::Linear(volume));
            commands.spawn((
                AudioPlayer::new(asset_server.load(&track.path)),
                play,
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
    /// Title fades it out. Headless, with no audio device and no sinks.
    #[test]
    fn title_music_survives_create_and_fades_out_when_leaving() {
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
        assert_eq!(phase(&app), MusicPhase::Silent);
        assert_eq!(track(&app), None);

        let voices = app
            .world_mut()
            .query::<&MusicVoice>()
            .iter(app.world())
            .count();
        assert_eq!(voices, 0, "the finished sink is despawned");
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
    }
}
