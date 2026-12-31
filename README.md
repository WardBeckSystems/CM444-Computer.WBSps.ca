# CM444 COMPUTER

<!-- made:blocks -->
## Block diagrams

Solid lines: audio or data. Dotted lines: side chain or control. What each block does: [BLOCKS.md](BLOCKS.md).

### CM444 Computer

```mermaid
flowchart LR
    CM444__counters(["SYSTEM COUNTERS"])
    CM444__processes["TAP PROCESSES"]
    CM444__tick["ONE SECOND TICK"]
    CM444__spread["THREAD GROUPS"]
    CM444__rules>"BOTTLENECK RULES"]
    CM444__checks>"LINUX CHECKS"]
    CM444__hold["LOG HOLD"]
    CM444__log(["TAP LOG"])
    CM444__state[("STATE AND HISTORY")]
    CM444__api(["GET /api/computer"])
    CM444__counters --> CM444__processes
    CM444__counters --> CM444__tick
    CM444__processes --> CM444__tick
    CM444__processes --> CM444__spread
    CM444__spread --> CM444__state
    CM444__tick --> CM444__state
    CM444__tick --> CM444__rules
    CM444__processes --> CM444__rules
    CM444__rules --> CM444__state
    CM444__checks --> CM444__state
    CM444__rules --> CM444__hold
    CM444__checks --> CM444__hold
    CM444__hold --> CM444__log
    CM444__state --> CM444__api
```

<!-- /made:blocks -->

<!-- made:top -->
| Module | What it does | Live module | Archive document | Core code |
|---|---|---|---|---|
| **CM444 Computer** | THE TAP'S COMPUTER AND ITS LOAD | [#data-3](https://xtm.wbsps.ca/#data-3) | new module | [wbs-computer](https://github.com/WardBeckSystems/CM444-Computer.WBSps.ca/tree/main/rust/src) |
<!-- /made:top -->

CM444 COMPUTER shows the computer that the Ward-Beck Audio Tap runs on, and how the Tap's load is spread.

- The XTM shows it in **DATA → ANALYZERS**, after NIELSEN.
- The Tap runs it (`GET /api/computer`, crate `wbs-computer`).
- The user asked for it (user, 2026-12-12: "a computer module that is really a computer and process diagnosis. how is
  the dsp load spread … cpu usage … ram usage … bottle necks … could also be with the logging").

## Manual

<!-- made:manual -->
The same manual is in the console: put the pointer on the module and press **?**.

### CM444 Computer

#### What it is for

The CM444 shows how busy the computer of the Audio Tap is. Use it when the sound breaks, to see if the computer is too slow and which part of the Tap is the cause.

#### How it works

The module reads the computer once each second. The upper part shows the whole machine and the lower part shows the Tap. For the Tap, 100 % is one full core, so the number can be more than 100. Red marks a part that is too busy. When the module finds a real problem, it shows the yellow alarm BOTTLENECK.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **Alarm** | Shows BOTTLENECK, NO TAP or CANNOT SEE in yellow. Hold the pointer on it to read the reason. |
| 2 | **DRAWING IN SOFTWARE** | On the face when the browser has no graphics processor. Comes when the browser draws without the graphics processor. The screens then load the computer. |
| 3 | **Five-minute screen** | Shows the CPU (processor) of the machine in green, the CPU of the Tap in yellow and the memory of the Tap in red. |
| 4 | **Cores** | Show one bar for each core. A bar is red from 95 %. |
| 5 | **CPU** | Shows the load of the whole machine and the number of cores. |
| 6 | **TAP CPU** | Shows the load of the Tap. 100 % is one core. |
| 7 | **RAM** | Shows the memory in use and the whole memory in GB. |
| 8 | **TAP RAM** | Shows the memory of the Tap. |
| 9 | **THREADS** | Shows how many threads the Tap has, and how many modules or processes. |
| 10 | **LOAD** | Shows the load average of 1, 5 and 15 minutes. Windows does not have this line. |
| 11 | **PAGES** | Shows how many pages use the Tap and how long the oldest is open. HEADLESS counts pages without a window. The line is red when one of them is open for 1 hour. |
| 12 | **SPREAD** | Lists the eight busiest parts of the Tap, the busiest at the top. A row is red from 85 % of a core. The heading is PROCESSES when the Tap has many processes, and OFF marks a stopped one. |

#### How to find the cause of broken sound

1. Look at the alarm and hold the pointer on it.
2. Read CPU and look at the cores.
3. Read the top row of SPREAD.
4. Turn off the module that the row names, if you do not need it.
5. Look at the five-minute screen for one minute.

**Result:** The yellow line goes down and the alarm goes away.

#### How to make sure that the computer is ready for a show

1. Start all modules that the show needs.
2. Wait five minutes.
3. Look for red bars and red rows.
4. Compare the start and the end of the red memory line.

**Result:** Nothing is red and the memory line does not go up all the time.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| One core is red, but CPU is low. | One part of the Tap fills one core, and its work cannot spread. | Look for the red row in SPREAD and make that module do less. |
| The machine is busy, but TAP CPU is low. | Another program uses the computer. | Close the other programs. |
| DRAWING IN SOFTWARE is on the face. | The browser does not use the graphics processor. | Turn on the graphics processor in the settings of the browser and start it again. |
| A screen shows NO TAP. | The Audio Tap does not run on this computer. | Start the Ward-Beck Audio Tap. |
<!-- /made:manual -->

## Front

<!-- made:front -->
<img src="docs/front.png" alt="The front of the CM444 Computer" height="560">
<!-- /made:front -->

## In its bucket

<!-- made:bucket -->
<img src="docs/bucket.png" alt="The whole bucket: DATA in the XTM" width="100%">
<!-- /made:bucket -->

## Its board

<!-- made:board -->
Hold the model number CM444 for 0.6 s: the board opens.

<img src="docs/pcb.png" alt="The board: IN, GUIDE, CIRCUIT, SETTINGS, OUT" width="100%">
<!-- /made:board -->

## How to use

<!-- made:use -->
Open the XTM at [#data-3](https://xtm.wbsps.ca/#data-3). The [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap) must run on the same computer.

1. WATCH CPU. It is the whole machine.
2. WATCH TAP CPU. One full core is 100.
3. WATCH SPREAD. The busiest module is on top.
4. WATCH for red. That part is too busy.
5. WATCH for a yellow alarm. Point at it.
<!-- /made:use -->

1. Look at CPU and RAM first: the whole machine. Then TAP CPU and TAP RAM: the part that the Tap takes of it. TAP CPU
   counts cores: 200 % is two full cores.
2. Look at SPREAD to see which module makes the load. The busiest is on top. In a split Tap the list says PROCESSES.
3. Red means too much: a full core, a busy thread, a stopped process, or a test page that was left open.
4. If BOTTLENECK blinks, rest the pointer on it. The text says what is short, and for some faults how to repair it.
5. If the fault is gone before you look, open the Logging bucket: a bottleneck of 10 s or more is in the log.

There is nothing to set, and looking changes nothing.

## Controls

| On the face | What it shows |
|---|---|
| The screen | Five minutes: the machine's CPU (green), the Tap's CPU (yellow, 100 % = one core), the Tap's memory (red) |
| CORES | One bar for each core: how busy the core is now. The bar is red when the core is pinned (≥ 95 %). |
| CPU · TAP CPU · RAM · TAP RAM · THREADS · LOAD | The machine and the Tap, now |
| PAGES | The pages connected to the Tap: how many, how many headless, how long the oldest is open (`3 · 2 HEADLESS · 7 H`). The tooltip lists each page: its origin, headless or not, how long open and since when, its streams (`flow`, `meters`, `ingest`, `egress`). Red when a headless page is open 1 h or more: a test left it running. No IP addresses. |
| SPREAD | The Tap's work by module: its threads in groups by name (`venue-hockey`, `rx3-aoip`, `http` …), each a share of a core. A number after a separator is a copy (`http-33` is in `http`); a number after a letter is part of the name (`a566`, `rack-M464`). Each Tap thread starts with a name `<module>-<job>` (`wbs_common::spawn_named`, at most 15 bytes). A group is red when one thread holds most of a core (that work cannot spread). |
| PROCESSES | In a split Tap (`WBS_PROCESSES=racks`), the SPREAD lists the Tap's processes (GET /api/processes): one row for each, the busiest first, a stopped one red (OFF). The tooltip gives `ward-beck-<name>`, its PID (444nnn when the binary has cap_checkpoint_restore), memory, threads, restarts and its plugins or worker. TAP CPU, TAP RAM and THREADS are the sums of all processes. Why: user, 2026-12-13: "Each turret and each panel and each NMOS and each control should be a process there", "all names". |
| BOTTLENECK | Yellow, blinking: a thread that holds ≥ 85 % of a core, a core ≥ 95 %, memory ≥ 90 %, swap in use, Tap memory that keeps growing over five minutes, (Linux) PipeWire's data loop not real-time: "add the user to the pipewire group and log in again" (read once a minute), or (Linux) the Tap's own 1 ms audio threads not real-time (`tap-rt`, read each 10 s): "Tap audio not real-time (2 of 9 threads: coms, router): add the user to the pipewire group (or give @audio rtprio) and log in again". The threads ask real time themselves (`wbs_common::rt::promote`, Ward-Beck-Audio-Tap#34); the check reads their policy in `/proc` (this process and, in a split Tap, its sibling processes), so it also sees a thread that dropped back at the runaway limit. It also shows `running, nothing routed` (Linux): the Tap takes 20 % of a core or more while the ROUTER has no route. |
| DRAWING IN SOFTWARE | Yellow, blinking, one line: the page has no GPU WebGL2 (Chrome with `--disable-gpu`, or a blocklisted GPU, draws with SwiftShader and the screens cost 20–80 ms a frame). Nothing when the GPU draws. Read once, when the face is built (XTM.WBSps.ca#110). |

The Tap writes a bottleneck to its log when it held 10 s, and its clearing when it was gone 10 s (area `computer`).
Thus the Logging bucket keeps a bottleneck that came and went, and a core that flaps each second gives two lines, not one
each second. BOTTLENECK and `bottlenecks[]` do not wait: they show each second.

Without the Tap, the module shows **NO TAP**. When the Tap cannot read the counters, it shows **CANNOT SEE**.

Windows has no load average: there the LOAD line is hidden, and the swap is not shown.

## Ins and outs

<!-- made:io -->
In: nothing; out: data only, no audio.
<!-- /made:io -->

## API

<!-- made:api -->
The Tap answers on `http://localhost:8467`. The answers below are from a Tap with no settings, cut where "…" stands. Send a body with `curl -s localhost:8467/<route> -d '<body>'`.

**`GET /api/computer`**

```json
{
  "seen": true,
  "machine": {
    "cpu": 25.4,
    "cores": [11.2, 12.9, "… 6 more"],
    "load": [0.5, 0.5, 0.5],
    "mem_total_mb": 15625,
    "mem_used_mb": 7812,
    "mem_pct": 50,
    "swap_used_mb": 0
  },
  "tap": { "cpu": 20.9, "rss_mb": 372, "threads": 274, "groups": 187 },
  "spread": [
    { "name": "aes67-tx", "cpu": 7, "threads": 2, "hottest": 4, "hottest_name": "aes67-tx" },
    "… 186 more"
  ],
  "bottlenecks": [
    { "key": "tap-rt", "what": "Tap audio not real-time (70 of 70 threads: aes67-tx, coms, c …" },
    "… 1 more"
  ],
  "history": {
    "every_s": 1,
    "fields": ["machine_cpu", "tap_cpu", "tap_rss_mb"],
    "points": [[41.9, 0, 146], "… 162 more"]
  },
  "pages": []
}
```

**`POST /api/computer`**
<!-- /made:api -->

The module has no `POST` route.

`GET /api/computer`. The Tap reads the system's counters one time each second: Linux `/proc`, the Windows API or the
macOS Mach API. On other systems, `seen: false`.

| Field | Contents |
|---|---|
| `seen` | `true` when the counters are readable; else `false` and `why` |
| `machine` | `cpu`, `cores[]`, `load` (empty on Windows), `mem_total_mb`, `mem_used_mb`, `mem_pct`, `swap_used_mb` (`null` on Windows) |
| `tap` | `cpu`, `rss_mb`, `threads`, `groups` |
| `spread[]` | `name`, `cpu`, `threads`, `hottest`, `hottest_name` |
| `bottlenecks[]` | `key`, `what` |
| `history` | Five minutes, one point each second: `machine_cpu`, `tap_cpu`, `tap_rss_mb` |
| `pages[]` | The pages with a stream open to the Tap, the oldest first: `origin` (no IP address), `headless`, `open_s`, `since`, `streams` (open streams by kind). The Tap host adds it (`host/src/pages.rs`), not this crate: the host is the process that the pages connect to. A page is one tab: the XTM sends `page=<id>` on its flow and its meter stream. |

The module watches every process of a split Tap (Linux) for less than 2 % of a core: each second one read for each
process, and the threads of a fifth of the processes. Thus `spread[]` is the mean of the last five seconds there. A
process that is busy enough to have a hot thread has its threads read each second.

## Hooks and handles

<!-- made:hooks -->
### DSP and engine

Crate [`wbs-computer`](https://github.com/WardBeckSystems/CM444-Computer.WBSps.ca/tree/main/rust/src)

| Public item | What it does |
|---|---|
| `fn plug()` | Plugs CM444 into the host and starts the sampler. |
| `fn status() -> Value` | GET /api/computer: the last second and five minutes of history. |
| `fn group_of(name: &str) -> String` | Gives the group of a thread name: the number of a numbered copy is removed (`http-33` → `http`, `rack-M462.2` → `rack-M462`). |
| `fn start()` | Starts the sampler thread (only one time). |

### Face

| Export | File | What it is |
|---|---|---|
| `processRows(processes)` | [web/index.ts](web/index.ts) | Gives the rows of the PROCESSES list (the busiest first, a stopped process first of all) and the sums of all processes with the supervisor: CPU (100 % = one … |
| `pagesLine(pages)` | [web/index.ts](web/index.ts) | Gives the PAGES line, its tooltip and whether it is red. |
| `const computerFace` | [web/index.ts](web/index.ts) | Gives the HTML of the CM444 module. |
| `class ComputerModule` | [web/index.ts](web/index.ts) | The CM444 module: its element, its poll and its paint. |

`data-*` handles (the code looks for them): `data-cm`.

`data-*` marks (the face writes them; the XTM's shell or CSS reads them): `data-rack-units`.
<!-- /made:hooks -->

## Build with it

<!-- made:build -->
The crate `wbs-computer` is a member of the workspace of the [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap), where this repo is `modules/Computer.WBSps.ca`. It builds there, not alone. Another crate of the workspace uses it with:

```toml
[dependencies]
wbs-computer = { path = "../../Computer.WBSps.ca/rust" }
```

The example [rust/examples/use_it.rs](rust/examples/use_it.rs):

```rust
//! Reads this computer for three seconds, and gives what the CM444 shows.

use std::{thread::sleep, time::Duration};

fn main() {
    wbs_computer::start(); // the sampler thread: one reading each second
    sleep(Duration::from_secs(3));
    println!("{:#}", wbs_computer::status());
    // the threads are added up by their group
    assert_eq!(wbs_computer::group_of("http-33"), "http");
}
```

Build and test:

```sh
git clone --recurse-submodules https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap && cd Ward-Beck-Audio-Tap
cargo test -p wbs-computer
cargo run -p wbs-computer --example use_it

# the face, in the XTM
git clone --recurse-submodules https://github.com/WardBeckSystems/XTM.WBSps.ca && cd XTM.WBSps.ca
npm install && npx vite
```
<!-- /made:build -->

## Reuse it

<!-- made:reuse -->
- **As a Tap plugin**: `wbs-computer` plugs into the Audio Tap. Put it in the dependencies of `host/`; the host finds its `plug()`. Leave it out, and the Tap runs without it.
- **As a face**: the XTM mounts this repo as `Computer.WBSps.ca/`. The face imports the parts that it shares (the module shell, the dot screens) from the `src/` of the XTM, so it runs inside the XTM or a page with that folder. The XTM uses it so (`src/views/data-stream-view.ts`):

  ```ts
  import { ComputerModule } from '../../Computer.WBSps.ca/web';
  ```
- **Licence**: Apache 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)). Keep the notices. Ward-Beck Systems is a trademark; the licence does not cover the name.
<!-- /made:reuse -->

- **In a Tap.** Call `wbs_computer::plug()`: it starts the reader and serves `GET /api/computer`.
- **In another Rust program.** Call `wbs_computer::start()` once, then read `wbs_computer::status()` as often as you want:
  the same JSON as the API. It then measures your program in place of the Tap. `group_of` adds threads up by module; its
  doc comment has an example that the test runs. The fault "running, nothing routed" has a meaning only in a Tap.
- **From other software.** Poll `GET /api/computer`, at most once a second: the values change no faster.
- **The face.** `ComputerModule` in `web/index.ts` gives one element (`el`) that polls only while it shows. It imports
  shared files of the XTM (`../../src/…`), so it builds inside it.

## Test

<!-- made:test -->
The tests and the procedure by hand: [TEST.md](TEST.md). From the XTM's folder:

```sh
node tools/module-test.mjs Computer.WBSps.ca
```
<!-- /made:test -->

## MIDI 2.0

The CM444 has no parameters, thus it has no MIDI 2.0 device. The draft profile lists no parameters.

The draft profile is in [midi/README.md](midi/README.md) and `midi/profile.json`. A tool writes these files: do not edit them.

## Files

| File | Job |
|---|---|
| `module.json` | The card of the module: its board, this README and the checks read it |
| `rust/src/lib.rs` | The state, `GET /api/computer`, the thread groups and the start |
| `rust/src/sampler.rs` | The tick each second: the shares, the spread and the bottleneck rules |
| `rust/src/hold.rs` | The hold time of the bottleneck log: 10 s in, 10 s out |
| `rust/src/pipewire.rs` | Linux: once a minute, the scheduling policy of PipeWire's `pw-data-loop` (SCHED_OTHER = a bottleneck) |
| `rust/src/tap_real_time.rs` | Linux: each 10 s, the scheduling policy of the Tap's 1 ms audio threads (router, coms, coms-line/pnl/stn, faders, stage, venue-, rack-, microcom-mix, aes67-tx); one SCHED_OTHER = the bottleneck `tap-rt` |
| `rust/src/idle.rs` | Linux: each 10 s, the fault "running, nothing routed" (`idle-load`) |
| `rust/src/linux.rs` | The Linux back end: the reads of the `/proc` counters |
| `rust/src/windows.rs` | The Windows back end: the same counters from the Windows API |
| `rust/src/macos.rs` | The macOS back end: the same counters from the Mach and BSD API |
| `rust/src/none.rs` | The back end for other systems: it cannot read (`seen: false`) |
| `rust/src/plugin.rs` | The plugin for the Tap host: the route and the device |
| `rust/examples/use_it.rs` | Reads this computer from another Rust program |
| `rust/build.rs` | Writes the plugin's endpoint catalogue |
| `web/index.ts` | The face: the CM444 module, its poll and its paint |
| `web/computer.css` | The face's styles |
| `test/module-test.json` | The checks for `tools/module-test.mjs` (see [TEST.md](TEST.md)) |

## Install and deploy

The Audio Tap contains this module. The module has no install step of its own.

1. Install the Tap: [Linux steps](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap/blob/main/linux/README.md). Linux is the only build that is tested with system audio.
2. Open <https://xtm.wbsps.ca>. With the `-site` download, you can open <http://localhost:8467/> with no network.

To deploy a change, commit it in this repository. Then move the submodule pointer in the XTM and in the Tap.

## Test this repository alone

A clone of this repository is enough: the shared crates come from git.

```sh
cargo test --locked --manifest-path rust/Cargo.toml
```

## Licence

Licensed under the Apache License 2.0 (see LICENSE and NOTICE). © 2016 Tony Kuzub, contributor and maintainer.
