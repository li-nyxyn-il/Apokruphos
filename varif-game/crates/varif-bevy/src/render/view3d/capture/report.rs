//! What the capture found, as a table to read and the frames to chart.

use std::fmt::Write;

use super::path::{Limits, Path};
use super::score::Shimmer;

/// The frame time the game is meant to keep, in milliseconds: 60 a second.
pub const FRAME_BUDGET_MS: f64 = 1000.0 / 60.0;

/// What one path measured.
#[derive(Clone, Debug, Default)]
pub struct Measured {
    /// Each frame's time, in milliseconds.
    pub times: Vec<f64>,
    pub shimmer: Vec<Shimmer>,
    /// The share of the albedo view's surfaces in the palette, in percent.
    pub in_palette: Option<f64>,
}

/// Frame times in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Times {
    pub average: f64,
    /// 99 frames in 100 were at least this quick.
    pub p99: f64,
    pub worst: f64,
}

impl Times {
    pub fn of(times: impl IntoIterator<Item = f64>) -> Times {
        let mut times: Vec<f64> = times.into_iter().collect();
        times.sort_by(f64::total_cmp);
        let Some(&worst) = times.last() else {
            return Times::default();
        };
        Times {
            average: times.iter().sum::<f64>() / times.len() as f64,
            p99: times[(times.len() * 99).div_ceil(100) - 1],
            worst,
        }
    }
}

impl Measured {
    /// The worst frame's shimmer, each number by itself.
    pub fn worst_shimmer(&self) -> Shimmer {
        self.shimmer
            .iter()
            .fold(Shimmer::default(), |worst, frame| Shimmer {
                changed: worst.changed.max(frame.changed),
                flicker: worst.flicker.max(frame.flicker),
                unexplained: worst.unexplained.max(frame.unexplained),
                sparkles: worst.sparkles.max(frame.sparkles),
            })
    }

    /// The numbers over `limits`, by name.
    pub fn over(&self, limits: &Limits) -> Vec<&'static str> {
        let worst = self.worst_shimmer();
        [
            ("changed", worst.changed, limits.changed),
            ("flicker", worst.flicker, limits.flicker),
            ("unexplained", worst.unexplained, limits.unexplained),
        ]
        .into_iter()
        .filter(|(_, found, limit)| limit.is_some_and(|limit| *found > limit))
        .map(|(name, _, _)| name)
        .chain(
            self.in_palette
                .is_some_and(|share| share < 100.0)
                .then_some("palette"),
        )
        .collect()
    }
}

/// The report's text, under `about` (the machine and the settings).
pub fn report(about: &str, paths: &[(Path, Measured)]) -> String {
    let all = Times::of(paths.iter().flat_map(|(_, m)| m.times.iter().copied()));
    let mut text = format!(
        "# 3D view capture\n\n{about}\n\n\
         Frame time over every path: average {:.2} ms, 99th percentile {:.2} ms, worst {:.2} ms \
         (60 a second is {FRAME_BUDGET_MS:.2} ms).\n\n\
         ## Frame times, in milliseconds\n\n\
         | Path | | Average | 99th | Worst |\n| --- | --- | --- | --- | --- |\n",
        all.average, all.p99, all.worst
    );
    for (path, measured) in paths {
        let times = Times::of(measured.times.iter().copied());
        let _ = writeln!(
            text,
            "| {} | {} | {:.2} | {:.2} | {:.2} |",
            path.id, path.what, times.average, times.p99, times.worst
        );
    }
    text.push_str(
        "\n## Shimmer, in each path's worst frame\n\n\
         Percentages of the picture, with the limit in brackets (PLACEHOLDER limits). \
         Water, creatures and the party are left out.\n\n\
         | Path | Changed | Flicker | Unexplained | Sparkles | In palette | |\n\
         | --- | --- | --- | --- | --- | --- | --- |\n",
    );
    for (path, measured) in paths {
        let worst = measured.worst_shimmer();
        let cell = |found: f64, limit: Option<f64>| match limit {
            Some(limit) => format!("{found:.2} ({limit})"),
            None => format!("{found:.2}"),
        };
        let over = measured.over(&path.limits);
        let _ = writeln!(
            text,
            "| {} | {} | {} | {} | {} | {} | {} |",
            path.id,
            cell(worst.changed, path.limits.changed),
            cell(worst.flicker, path.limits.flicker),
            cell(worst.unexplained, path.limits.unexplained),
            worst.sparkles,
            measured
                .in_palette
                .map_or("-".to_string(), |share| format!("{share:.2} (100)")),
            if over.is_empty() {
                "pass".to_string()
            } else {
                format!("over: {}", over.join(", "))
            }
        );
    }
    text
}

/// Every frame's numbers, as a table for a spreadsheet.
pub fn frames_csv(paths: &[(Path, Measured)]) -> String {
    let mut text = "path,frame,ms,changed,flicker,unexplained,sparkles\n".to_string();
    for (path, measured) in paths {
        let frames = measured.times.len().max(measured.shimmer.len());
        for frame in 0..frames {
            let _ = write!(text, "{},{frame},", path.id);
            if let Some(ms) = measured.times.get(frame) {
                let _ = write!(text, "{ms:.3}");
            }
            // The first frame has nothing before it to compare with.
            match frame.checked_sub(1).and_then(|i| measured.shimmer.get(i)) {
                Some(s) => {
                    let _ = writeln!(
                        text,
                        ",{:.4},{:.4},{:.4},{}",
                        s.changed, s.flicker, s.unexplained, s.sparkles
                    );
                }
                None => text.push_str(",,,,\n"),
            }
        }
    }
    text
}
