//! A track that plays round and round without a gap.
//!
//! Bevy's own looping keeps every sample it has decoded, which for a piece of
//! eight minutes is near 200 MB. This decodes the file afresh each time round
//! instead, so only the file itself stays in memory.

use std::num::NonZero;
use std::time::Duration;

use bevy::audio::{AudioSource, Decodable, Source};
use bevy::prelude::*;

/// A sound file to play without end.
#[derive(Asset, TypePath, Clone)]
pub struct LoopingTrack(pub AudioSource);

impl Decodable for LoopingTrack {
    type Decoder = LoopingDecoder;

    fn decoder(&self) -> LoopingDecoder {
        LoopingDecoder {
            source: self.0.clone(),
            lap: self.0.decoder(),
        }
    }
}

/// The samples of a [`LoopingTrack`].
pub struct LoopingDecoder {
    source: AudioSource,
    lap: <AudioSource as Decodable>::Decoder,
}

impl Iterator for LoopingDecoder {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(sample) = self.lap.next() {
            return Some(sample);
        }
        // An empty file ends here instead of going round for ever.
        self.lap = self.source.decoder();
        self.lap.next()
    }
}

impl Source for LoopingDecoder {
    /// Never `Some(0)`, which would say that the sound is over.
    fn current_span_len(&self) -> Option<usize> {
        self.lap.current_span_len().filter(|&left| left > 0)
    }

    fn channels(&self) -> NonZero<u16> {
        self.lap.channels()
    }

    fn sample_rate(&self) -> NonZero<u32> {
        self.lap.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shortest of the game's loops, once round and into the next lap.
    #[test]
    fn a_track_goes_round_to_its_first_sample_and_loses_none() {
        let source = AudioSource {
            bytes: include_bytes!("../../../../assets/audio/music/main_theme.ogg")
                .as_slice()
                .into(),
        };
        let once: Vec<f32> = source.decoder().collect();
        assert!(once.len() > 48_000 * 2 * 60);
        let mut round = LoopingTrack(source).decoder();
        assert!(once.iter().all(|&sample| round.next() == Some(sample)));
        assert_ne!(round.current_span_len(), Some(0));
        assert!(once
            .iter()
            .take(96_000)
            .all(|&sample| round.next() == Some(sample)));
    }
}
