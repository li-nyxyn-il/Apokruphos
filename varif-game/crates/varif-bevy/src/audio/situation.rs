//! Where the party is, as the music hears it: the names `audio.ron` may give
//! a track to, the most particular first.

use std::sync::OnceLock;

use varif_core::{Climates, SkyState, World};

use crate::game::Mode;

const WEATHER_RON: &str = include_str!("../../../../data/world/weather.ron");

fn climates() -> Option<&'static Climates> {
    static CLIMATES: OnceLock<Option<Climates>> = OnceLock::new();
    CLIMATES
        .get_or_init(|| Climates::parse(WEATHER_RON).ok())
        .as_ref()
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

/// The name of an act's title in `audio.ron`. The first act's is `Title`,
/// which an act with no song of its own falls back to.
pub fn title_key(act: usize) -> &'static str {
    match act {
        2 => "TitleAct2",
        3 => "TitleAct3",
        _ => "Title",
    }
}

/// What takes over from wherever the party is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// The page after the Pylgrym's death.
    Closing,
    /// A fight, until its last round has played.
    Fight,
}

/// What holds now, the most particular first. The first of these with a
/// track is what plays. `scene` is what the screen is given over to, if to
/// anything ([`Scene`]).
pub fn situations(mode: Mode, world: Option<&World>, scene: Option<Scene>) -> Vec<&str> {
    let mut now = Vec::new();
    if !matches!(mode, Mode::Title | Mode::Editor) {
        now.extend(scene.map(|scene| match scene {
            Scene::Closing => "Closing",
            Scene::Fight => "Fight",
        }));
    }
    if let (Mode::Camp | Mode::Strategic, Some(world)) = (mode, world) {
        if mode == Mode::Camp && !world.empty_seats().is_empty() {
            now.push("Mourning");
        }
        if world.at_leaguestone() {
            now.push("Leaguestone");
        }
        let sky = climates()
            .and_then(|climates| world.party_weather(climates))
            .map(|weather| weather.sky);
        if sky == Some(SkyState::Snow) {
            now.push("Snow");
        }
        if matches!(sky, Some(SkyState::Clear | SkyState::Haze)) && !world.is_daylight() {
            now.push("ClearNight");
        }
        let biome = match world.journey {
            Some(journey) => world.journey_biome(journey.from, journey.to),
            None => world.off_road_biome(),
        };
        now.extend(biome);
    }
    now.push(mode_key(mode));
    now
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::AUDIO_RON;
    use crate::game::testing::first_leg;
    use varif_core::{parse_audio, Command, GameMinutes};

    /// What plays in `world`, by the game's own audio file.
    fn plays(mode: Mode, world: &World, scene: Option<Scene>) -> Option<String> {
        let audio = parse_audio(AUDIO_RON).unwrap();
        audio
            .first_track(&situations(mode, Some(world), scene))
            .map(str::to_string)
    }

    /// The first leg, an hour out of the gate at `hour` under `sky`.
    fn on_the_road(hour: u32, sky: SkyState) -> World {
        let mut world = first_leg();
        let to = world.find_place("falls").unwrap();
        let time = GameMinutes::from_hours(1);
        world.apply(Command::Travel { to, time }).unwrap();
        world.leaguestones.clear();
        world.hour = hour;
        world.weather_override = Some(sky);
        world
    }

    #[test]
    fn the_road_plays_the_wilderness_by_day_and_the_stars_by_clear_night() {
        let road = Mode::Strategic;
        let day = on_the_road(12, SkyState::Clear);
        let wild = Some("the_wilderness_is_no_home");
        assert_eq!(plays(road, &day, None).as_deref(), wild);
        assert_eq!(plays(Mode::Camp, &day, None).as_deref(), wild);

        let night = on_the_road(0, SkyState::Clear);
        assert_eq!(
            plays(road, &night, None).as_deref(),
            Some("the_red_celestia")
        );
        let clouded = on_the_road(0, SkyState::Overcast);
        assert_eq!(plays(road, &clouded, None).as_deref(), wild);
    }

    #[test]
    fn snow_leaguestones_and_the_closing_page_have_their_own_music() {
        let mut world = on_the_road(0, SkyState::Snow);
        let road = Mode::Strategic;
        assert_eq!(plays(road, &world, None).as_deref(), Some("hyls_too_high"));

        let journey = world.journey.unwrap();
        let mut stone = first_leg().leaguestones[0];
        (stone.a, stone.b, stone.at) = (journey.from, journey.to, journey.walked);
        world.leaguestones = vec![stone];
        assert_eq!(plays(road, &world, None).as_deref(), Some("utukrotz"));
        let memory = Some("in_memory_of_who");
        assert_eq!(plays(road, &world, Some(Scene::Closing)).as_deref(), memory);
        assert_eq!(
            plays(Mode::Place, &world, Some(Scene::Closing)).as_deref(),
            memory
        );
    }

    #[test]
    fn mountains_play_hyls_too_high_by_day() {
        let mut world = on_the_road(12, SkyState::Clear);
        let journey = world.journey.unwrap();
        let key = |id| world.place(id).unwrap().key.clone();
        let road = (key(journey.from), key(journey.to));
        world.set_road_biomes([(road, vec![Some("vin_vonelhyl".to_string())])].into());
        assert_eq!(
            plays(Mode::Strategic, &world, None).as_deref(),
            Some("hyls_too_high")
        );
    }

    #[test]
    fn a_town_is_silent_whatever_the_sky() {
        let world = on_the_road(0, SkyState::Snow);
        assert_eq!(plays(Mode::Place, &world, None), None);
    }

    #[test]
    fn a_fight_has_its_own_music_in_town_and_out() {
        let world = on_the_road(0, SkyState::Snow);
        for mode in [Mode::Place, Mode::Strategic, Mode::Camp] {
            assert_eq!(
                plays(mode, &world, Some(Scene::Fight)).as_deref(),
                Some("darkest_sun")
            );
        }
    }
}
