// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The plugin for the Tap host: the route GET /api/computer.
//!
//! Why a separate file: the host contract (wbs-plugin) stays apart from the sampler. Used by: lib.rs (`plug`), the
//! host (it calls `wbs_computer::plug`).

use wbs_plugin::{json_reply, Plugin, RouteResult};

/// The CM444 plugin. Why: the host routes GET /api/computer to it.
struct ComputerPlugin;

impl Plugin for ComputerPlugin {
    wbs_plugin::endpoints!();
    /// The plugin's name. Why: the host lists and logs plugins by name.
    fn name(&self) -> &'static str {
        "computer"
    }
    /// Answers GET /api/computer. Why: the face's poll and the API card read it.
    fn get(&self, path: &str, _query: &str) -> Option<RouteResult> {
        (path == "/api/computer").then(|| Ok(json_reply(&crate::status())))
    }
}

/// Plugs CM444 into the host and starts the sampler.
///
/// Why: the host calls it at the start. The sampler runs from then, so that a bottleneck is logged also while the face is hidden.
pub fn plug() {
    wbs_plugin::register(&ComputerPlugin);
    crate::start();
}
