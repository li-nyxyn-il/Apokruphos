//! Logical buses and the perceptual volume curve.

use crate::settings::AudioSettings;
use varif_core::AudioBus;

/// The four logical buses. Master scales the other three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Master,
    Music,
    Ambience,
    Sfx,
}

impl Bus {
    /// The settings level of this bus, 0 to 100.
    pub fn level(self, settings: &AudioSettings) -> u8 {
        match self {
            Bus::Master => settings.master,
            Bus::Music => settings.music,
            Bus::Ambience => settings.ambience,
            Bus::Sfx => settings.sfx,
        }
    }

    /// The bus a track plays on.
    pub fn of_track(bus: AudioBus) -> Bus {
        match bus {
            AudioBus::Music => Bus::Music,
            AudioBus::Ambience => Bus::Ambience,
            AudioBus::Sfx => Bus::Sfx,
        }
    }
}

/// A slider 0 to 100 as a linear gain: `(v/100)^2`.
pub fn perceptual(level: u8) -> f32 {
    let v = f32::from(level.min(100)) / 100.0;
    v * v
}

/// The gain a sink should play at: `master * bus * track_gain * fade_alpha`,
/// each slider first put through [`perceptual`]. Muted is silence.
pub fn bus_volume(settings: &AudioSettings, bus: Bus, track_gain: f32, fade_alpha: f32) -> f32 {
    if settings.muted {
        return 0.0;
    }
    let master = perceptual(settings.master);
    let channel = match bus {
        Bus::Master => 1.0,
        Bus::Music | Bus::Ambience | Bus::Sfx => perceptual(bus.level(settings)),
    };
    master * channel * track_gain.max(0.0) * fade_alpha.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_curve_squares_each_slider_and_mute_is_silence() {
        assert_eq!(perceptual(0), 0.0);
        assert_eq!(perceptual(100), 1.0);
        assert!((perceptual(50) - 0.25).abs() < f32::EPSILON);

        let mut settings = AudioSettings::default();
        // Defaults: master 80, music 70. 0.8^2 * 0.7^2 * 1 * 1.
        let full = bus_volume(&settings, Bus::Music, 1.0, 1.0);
        let wanted = perceptual(80) * perceptual(70);
        assert!((full - wanted).abs() < 1e-6, "{full} vs {wanted}");

        let half_fade = bus_volume(&settings, Bus::Music, 1.0, 0.5);
        assert!((half_fade - wanted * 0.5).abs() < 1e-6);

        let gained = bus_volume(&settings, Bus::Music, 2.0, 1.0);
        assert!((gained - wanted * 2.0).abs() < 1e-6);

        settings.muted = true;
        assert_eq!(bus_volume(&settings, Bus::Music, 1.0, 1.0), 0.0);
        settings.muted = false;
        settings.master = 0;
        assert_eq!(bus_volume(&settings, Bus::Sfx, 1.0, 1.0), 0.0);
    }
}
