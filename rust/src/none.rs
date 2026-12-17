// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The back end for a system that is not Linux, Windows or macOS: it cannot read the counters.
//!
//! Why a separate file: the crate must build on each system. On this system, `GET /api/computer` says `seen: false`.
//!
//! Used by: lib.rs (as `os`), sampler.rs.

use crate::{Mem, Proc};
use std::collections::HashMap;

/// Tells that the counters are not readable. Why: the module says that it cannot see.
pub(crate) fn readable() -> bool {
    false
}

/// No cores. Why: the same functions as the other back ends.
pub(crate) fn cores() -> Vec<(u64, u64)> {
    Vec::new()
}

/// No memory values. Why: the same functions as the other back ends.
pub(crate) fn mem() -> Mem {
    Mem::default()
}

/// No process. Why: the same functions as the other back ends.
pub(crate) fn process(_pid: &str) -> Option<Proc> {
    None
}

/// No threads. Why: the same functions as the other back ends.
pub(crate) fn threads(_pid: &str) -> HashMap<u64, (String, u64)> {
    HashMap::new()
}

/// No load average. Why: the same functions as the other back ends.
pub(crate) fn load() -> Option<[f64; 3]> {
    None
}
