// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The hold time of the bottleneck log: a bottleneck goes into the log only after it held 10 seconds, and its clearing only
//! after it was gone 10 seconds.
//!
//! Why: on a loaded machine, each core flaps between "pinned" and "cleared" each sample. The log got 857 `[computer]`
//! lines in 5 minutes (Ward-Beck-Audio-Tap#27). The live list (`bottlenecks[]` of GET /api/computer) does not wait: the
//! sampler writes it each second, apart from this file.
//!
//! Used by: sampler.rs (one `step` each tick).

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The time that a bottleneck must hold before the log gets it, and must be gone before the log clears it.
/// Why: a shorter flap is load that comes and goes, not a bottleneck (Ward-Beck-Audio-Tap#27).
pub(crate) const HOLD: Duration = Duration::from_secs(10);

/// One line for the log. Why: the sampler writes it with `wbs_log` (the Logging rack); the tests read it.
#[derive(Debug, PartialEq)]
pub(crate) enum Line {
    /// The bottleneck held for HOLD: its message.
    Start(String),
    /// The logged bottleneck was gone for HOLD: its key.
    Clear(String),
}

/// One bottleneck key: when it came, when it was last seen, and if the log has it.
struct Seen {
    first: Instant,
    last: Instant,
    logged: bool,
}

/// The bottlenecks seen in the last HOLD, by key.
///
/// Why: the log needs the first and the last time of each key to wait the hold time in the two directions.
#[derive(Default)]
pub(crate) struct Hold {
    keys: HashMap<String, Seen>,
}

impl Hold {
    /// Takes the bottlenecks of one sample (key, message) at the time `now`, and gives the lines for the log.
    ///
    /// Why: one call each tick keeps the rule in one place; the time is an argument, so that the tests need no sleep.
    pub(crate) fn step(&mut self, now: Instant, present: &[(String, String)]) -> Vec<Line> {
        let mut out = Vec::new();
        for (bottleneck_key, message) in present {
            let seen = self.keys.entry(bottleneck_key.clone()).or_insert(Seen { first: now, last: now, logged: false });
            seen.last = now;
            if !seen.logged && now.duration_since(seen.first) >= HOLD {
                seen.logged = true;
                out.push(Line::Start(message.clone()));
            }
        }
        let mut gone: Vec<String> = Vec::new();
        for (bottleneck_key, seen) in &self.keys {
            if now.duration_since(seen.last) >= HOLD {
                gone.push(bottleneck_key.clone());
            }
        }
        gone.sort();
        for bottleneck_key in gone {
            if self.keys.remove(&bottleneck_key).is_some_and(|seen| seen.logged) {
                out.push(Line::Clear(bottleneck_key));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One bottleneck "core:0", for a sample.
    fn core_zero() -> Vec<(String, String)> {
        vec![("core:0".into(), "core 0 pinned at 99 %".into())]
    }

    #[test]
    fn a_bottleneck_shorter_than_the_hold_is_not_logged() {
        let (mut hold, start) = (Hold::default(), Instant::now());
        for second in 0..9 {
            assert!(hold.step(start + Duration::from_secs(second), &core_zero()).is_empty());
        }
        for second in 9..30 {
            assert!(hold.step(start + Duration::from_secs(second), &[]).is_empty());
        }
    }

    #[test]
    fn a_held_bottleneck_is_logged_once_and_cleared_after_the_hold() {
        let (mut hold, start) = (Hold::default(), Instant::now());
        let mut lines = Vec::new();
        for second in 0..20 {
            lines.extend(hold.step(start + Duration::from_secs(second), &core_zero()));
        }
        assert_eq!(lines, vec![Line::Start("core 0 pinned at 99 %".into())]);
        lines.clear();
        for second in 20..29 {
            lines.extend(hold.step(start + Duration::from_secs(second), &[]));
        }
        assert!(lines.is_empty(), "cleared before 10 seconds gone");
        assert_eq!(hold.step(start + Duration::from_secs(29), &[]), vec![Line::Clear("core:0".into())]);
    }

    #[test]
    fn a_flapping_core_gives_two_lines_not_one_each_sample() {
        // Present on even seconds, gone on odd seconds, for 5 minutes: the old rule gave 300 lines.
        let (mut hold, start) = (Hold::default(), Instant::now());
        let mut line_count = 0;
        for second in 0..300 {
            let present = if second % 2 == 0 { core_zero() } else { Vec::new() };
            line_count += hold.step(start + Duration::from_secs(second), &present).len();
        }
        for second in 300..320 {
            line_count += hold.step(start + Duration::from_secs(second), &[]).len();
        }
        assert_eq!(line_count, 2);
    }
}
