// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! CM444 COMPUTER plugs in GET /api/computer.

use wbs_plugin::{json_reply, Plugin, RouteResult};

struct ComputerPlugin;

impl Plugin for ComputerPlugin {
    wbs_plugin::endpoints!();
    fn name(&self) -> &'static str {
        "computer"
    }
    fn get(&self, path: &str, _query: &str) -> Option<RouteResult> {
        (path == "/api/computer").then(|| Ok(json_reply(&crate::status())))
    }
}

/// Plug CM444 into the host.
pub fn plug() {
    wbs_plugin::register(&ComputerPlugin);
    crate::start();
}
