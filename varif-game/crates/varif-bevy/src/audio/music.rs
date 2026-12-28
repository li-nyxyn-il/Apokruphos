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
    /// left alone, so a title subscreen does not restart it. Another track
    /// waits for the one playing to fade out: ask again each frame. A track
    /// asked for again while it fades comes back to full.
    pub fn want(&mut self, wanted: Option<&str>) {
        if self.phase == MusicPhase::Silent {
            if let Some(track) = wanted {
                self.track = Some(track.to_string());
                self.alpha = 1.0;
                self.phase = MusicPhase::Playing;
            }
        } else if self.track.as_deref() == wanted {
            self.alpha = 1.0;
            self.phase = MusicPhase::Playing;
        } else {
            self.phase = MusicPhase::FadingOut;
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

/// The track the game has settled on, and the one that may take its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicChoice {
    track: Option<String>,
    /// Whether it was chosen out in the world, and not by a screen.
    in_world: bool,
    waiting: Option<String>,
    waited: f32,
}

impl MusicChoice {
    /// The track to play when `wanted` suits the moment. Out in the world a
    /// new one must suit for `settle_secs` on end first; a screen, like the
    /// title or the closing page, has its music at once.
    pub fn settle(
        &mut self,
        wanted: Option<&str>,
        in_world: bool,
        dt: f32,
        settle_secs: f32,
    ) -> Option<&str> {
        if self.track.as_deref() == wanted || !(in_world && self.in_world) {
            self.take(wanted);
        } else {
            if self.waiting.as_deref() != wanted {
                self.waiting = wanted.map(str::to_string);
                self.waited = 0.0;
            }
            self.waited += dt.max(0.0);
            if self.waited >= settle_secs {
                self.take(wanted);
            }
        }
        self.in_world = in_world;
        self.track.as_deref()
    }

    fn take(&mut self, wanted: Option<&str>) {
        if self.track.as_deref() != wanted {
            self.track = wanted.map(str::to_string);
        }
        self.waiting = None;
        self.waited = 0.0;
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

    #[test]
    fn a_new_track_waits_for_the_old_one_to_fade() {
        let mut fade = MusicFade::default();
        fade.want(Some("road"));
        fade.want(Some("stars"));
        assert_eq!(fade.phase, MusicPhase::FadingOut);
        assert_eq!(fade.track.as_deref(), Some("road"));
        fade.tick(1.0, 1.5);
        fade.want(Some("road"));
        assert_eq!((fade.phase, fade.alpha), (MusicPhase::Playing, 1.0));

        fade.want(Some("stars"));
        assert!(fade.tick(1.5, 1.5));
        fade.want(Some("stars"));
        assert_eq!(fade.track.as_deref(), Some("stars"));
        assert_eq!((fade.phase, fade.alpha), (MusicPhase::Playing, 1.0));
    }

    #[test]
    fn a_border_crossed_and_crossed_back_does_not_change_the_music() {
        let mut choice = MusicChoice::default();
        let mut hear = |wanted, in_world| {
            choice
                .settle(Some(wanted), in_world, 2.0, 5.0)
                .map(str::to_string)
                .unwrap()
        };
        assert_eq!(hear("theme", false), "theme");
        assert_eq!(hear("road", true), "road", "the title lets go at once");
        assert_eq!(hear("hills", true), "road");
        assert_eq!(hear("hills", true), "road");
        assert_eq!(hear("road", true), "road");
        assert_eq!(hear("hills", true), "road", "the wait starts again");
        assert_eq!(hear("hills", true), "road");
        assert_eq!(hear("hills", true), "hills");
        assert_eq!(hear("memory", false), "memory", "a screen has it at once");
    }
}
