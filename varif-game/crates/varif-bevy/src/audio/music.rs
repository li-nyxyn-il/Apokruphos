//! The music fade: which track is wanted, and how loud it is while it
//! starts or leaves.

/// Where the current music is in its fade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MusicPhase {
    #[default]
    Silent,
    Playing,
    FadingOut,
}

/// The music the mixer is playing, or fading out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicFade {
    pub track: Option<String>,
    pub alpha: f32,
    pub phase: MusicPhase,
}

impl MusicFade {
    /// Asks for `wanted`, or for silence. The same track already playing is
    /// left alone, so a title subscreen does not restart it.
    pub fn want(&mut self, wanted: Option<&str>) {
        match wanted {
            Some(track)
                if self.track.as_deref() == Some(track) && self.phase == MusicPhase::Playing => {}
            Some(track) => {
                self.track = Some(track.to_string());
                self.alpha = 1.0;
                self.phase = MusicPhase::Playing;
            }
            None if self.phase == MusicPhase::Playing => {
                self.phase = MusicPhase::FadingOut;
            }
            None => {}
        }
    }

    /// Advances a fade-out. Returns true when the finished track should be
    /// despawned.
    pub fn tick(&mut self, dt: f32, crossfade_secs: f32) -> bool {
        if self.phase != MusicPhase::FadingOut {
            return false;
        }
        if crossfade_secs <= 0.0 || !crossfade_secs.is_finite() {
            self.alpha = 0.0;
        } else {
            self.alpha = (self.alpha - dt.max(0.0) / crossfade_secs).max(0.0);
        }
        if self.alpha > 0.0 {
            return false;
        }
        self.track = None;
        self.phase = MusicPhase::Silent;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_the_title_fades_the_theme_out_and_then_goes_silent() {
        let mut fade = MusicFade::default();
        fade.want(Some("main_theme"));
        assert_eq!(fade.phase, MusicPhase::Playing);
        assert_eq!(fade.track.as_deref(), Some("main_theme"));
        assert_eq!(fade.alpha, 1.0);

        fade.want(Some("main_theme"));
        assert_eq!(
            fade.phase,
            MusicPhase::Playing,
            "the same track keeps playing"
        );

        fade.want(None);
        assert_eq!(fade.phase, MusicPhase::FadingOut);
        assert!(!fade.tick(0.75, 1.5));
        assert!((fade.alpha - 0.5).abs() < 1e-6, "{}", fade.alpha);
        assert!(fade.tick(0.75, 1.5));
        assert_eq!(fade.phase, MusicPhase::Silent);
        assert_eq!(fade.track, None);
        assert!(!fade.tick(1.0, 1.5), "already silent");
    }

    #[test]
    fn a_zero_crossfade_cuts_the_music_at_once() {
        let mut fade = MusicFade::default();
        fade.want(Some("main_theme"));
        fade.want(None);
        assert!(fade.tick(0.0, 0.0));
        assert_eq!(fade.phase, MusicPhase::Silent);
    }
}
