// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Reads this computer for three seconds, and gives what the CM444 shows.

use std::{thread::sleep, time::Duration};

fn main() {
    wbs_computer::start(); // the sampler thread: one reading each second
    sleep(Duration::from_secs(3));
    println!("{:#}", wbs_computer::status());
    // the threads are added up by their group
    assert_eq!(wbs_computer::group_of("http-33"), "http");
}
