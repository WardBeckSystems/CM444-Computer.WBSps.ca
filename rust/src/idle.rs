// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Linux only: the fault "running, nothing routed" (bottleneck `idle-load`): the Tap uses a fifth of a core or more
//! while the ROUTER has no route at all.
//!
//! Why: Ward-Beck-Audio-Tap#38: with nothing routed the Tap took 150-237 % of a core in modules, places and endpoints
//! that had no sound to work on, and nothing on the screen showed it. The rule of that issue: with nothing routed the
//! whole Tap stays under 20 % of one core. The line names the busiest processes (a split Tap) so that the one that
//! still works is found.
//!
//! How: each 10 s it adds the CPU ticks of every process of the Tap (this one, and its siblings when the parent is the
//! supervisor: tap_rt.rs `tap_pids`) and compares with the read before. Only when that is 20 % or more does it ask
//! GET /api/router (through the supervisor in a split Tap) whether any output has an input.
//!
//! Used by: sampler.rs (one `check` each tick).

use crate::proc::ticks;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The time between two reads. Why: a load that matters lasts; ten seconds smooth the starts.
const EVERY: Duration = Duration::from_secs(10);
/// The share of one core (%) over which an unrouted Tap is at fault. Why: the check of Ward-Beck-Audio-Tap#38.
pub(crate) const LIMIT: f64 = 20.0;
/// The bottleneck's key. Why: the face and the log key on it.
pub(crate) const KEY: &str = "idle-load";
/// The ticks in one second (USER_HZ). Why: process ticks become a share of a core.
const HZ: f64 = 100.0;

/// Gives the line of the fault: the Tap's share of a core and its three busiest processes.
pub(crate) fn what(total: f64, top: &[(String, f64)]) -> String {
    let names: Vec<String> = top.iter().take(3).map(|(n, c)| format!("{n} {c:.0} %")).collect();
    let more = if names.is_empty() { String::new() } else { format!(" (most: {})", names.join(", ")) };
    format!("running, nothing routed: the Tap takes {total:.0} % of a core with no route{more}")
}

/// Tells if the ROUTER status `v` (GET /api/router) has no route: no output with an input. False when the status
/// cannot be read (no router: nothing to say).
pub(crate) fn nothing_routed(v: &serde_json::Value) -> bool {
    v["outputs"].as_array().is_some_and(|o| o.iter().all(|x| x["inputs"].as_array().is_none_or(Vec::is_empty)))
}

/// Gives the status of the ROUTER, or Null. Why: the check asks it only when the load is over LIMIT.
fn router() -> serde_json::Value {
    wbs_plugin::route_get("/api/router", "").and_then(|r| wbs_plugin::params::reply_value(&r)).unwrap_or_default()
}

/// Gives (pid → (name, ticks)) of each process of the Tap. Why: the CPU of a process is the change of its ticks.
fn read() -> HashMap<String, (String, u64)> {
    crate::tap_rt::tap_pids()
        .into_iter()
        .filter_map(|pid| {
            let t = ticks(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?;
            let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default().trim().to_string();
            Some((pid, (name, t)))
        })
        .collect()
}

/// The last read, its time and the answer. Why: the sampler asks each second; the read runs each 10 s.
#[derive(Default)]
pub(crate) struct Check {
    at: Option<Instant>,
    last: HashMap<String, (String, u64)>,
    line: Option<String>,
}

impl Check {
    /// Gives the fault line when the Tap uses LIMIT or more of a core with nothing routed; None otherwise, or before
    /// the second read.
    pub(crate) fn check(&mut self, now: Instant) -> Option<String> {
        if self.at.is_some_and(|a| now.duration_since(a) < EVERY) {
            return self.line.clone();
        }
        self.tick(now)
    }

    /// Reads the ticks again and decides. Why: `check` calls it each EVERY.
    fn tick(&mut self, now: Instant) -> Option<String> {
        let dt = self.at.map(|a| now.duration_since(a).as_secs_f64()).unwrap_or(0.0);
        let cur = read();
        let mut per: Vec<(String, f64)> = cur
            .iter()
            .filter_map(|(pid, (name, t))| {
                let (_, was) = self.last.get(pid).filter(|(n, _)| n == name)?;
                Some((name.clone(), 100.0 * t.saturating_sub(*was) as f64 / HZ / dt.max(0.2)))
            })
            .collect();
        let first = self.at.is_none();
        self.at = Some(now);
        self.last = cur;
        if first {
            self.line = None;
            return None;
        }
        let total: f64 = per.iter().map(|p| p.1).sum();
        self.line = None;
        if total >= LIMIT && nothing_routed(&router()) {
            per.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            self.line = Some(what(total, &per));
        }
        self.line.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nothing_routed_is_no_output_with_an_input() {
        assert!(nothing_routed(&json!({"outputs": [{"inputs": []}, {"inputs": []}]})));
        assert!(!nothing_routed(&json!({"outputs": [{"inputs": []}, {"inputs": ["wbs-flow-ref-tone"]}]})));
        assert!(!nothing_routed(&serde_json::Value::Null), "no router: nothing to say");
    }

    #[test]
    fn the_line_names_the_busiest() {
        let l = what(150.4, &[("wb-turret-3".into(), 40.0), ("ward-beck-coms".into(), 30.2), ("ward-beck-venues".into(), 20.0), ("x".into(), 1.0)]);
        assert_eq!(l, "running, nothing routed: the Tap takes 150 % of a core with no route (most: wb-turret-3 40 %, ward-beck-coms 30 %, ward-beck-venues 20 %)");
    }

    #[test]
    fn the_first_read_says_nothing() {
        // One read gives no share yet; this test process is far under the limit anyway.
        let mut c = Check::default();
        assert_eq!(c.check(Instant::now()), None);
        assert_eq!(c.check(Instant::now()), None, "within 10 s: the same answer, no new read");
    }
}
