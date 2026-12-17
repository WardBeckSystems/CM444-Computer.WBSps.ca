# CM444 COMPUTER

CM444 COMPUTER shows the computer that the Ward-Beck Audio Tap runs on, and how the Tap's load is spread.

- The XTM shows it in **DATA → ANALYZERS**, after NIELSEN.
- The Tap runs it (`GET /api/computer`, crate `wbs-computer`).
- The user asked for it (user, 2026-12-12: "a computer module that is really a computer and process diagnosis. how is
  the dsp load spread … cpu usage … ram usage … bottle necks … could also be with the logging").

## How to use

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
| BOTTLENECK | Yellow, blinking: a thread that holds ≥ 85 % of a core, a core ≥ 95 %, memory ≥ 90 %, swap in use, a Tap process whose memory keeps growing over five minutes (in a split Tap, a hot thread and growing memory name their process: `router of wb-router holds 91 % of a core`), (Linux) PipeWire's data loop not real-time: "add the user to the pipewire group and log in again" (read once a minute), or (Linux) the Tap's own 1 ms audio threads not real-time (`tap-rt`, read each 10 s): "Tap audio not real-time (2 of 9 threads: coms, router): add the user to the pipewire group (or give @audio rtprio) and log in again". The threads ask real time themselves (`wbs_common::rt::promote`, Ward-Beck-Audio-Tap#34); the check reads their policy in `/proc` (this process or, in a split Tap, the supervisor and each of its processes), so it also sees a thread that dropped back at the runaway limit. |
| DRAWING IN SOFTWARE | Yellow, blinking, one line: the page has no GPU WebGL2 (Chrome with `--disable-gpu`, or a blocklisted GPU, draws with SwiftShader and the screens cost 20–80 ms a frame). Nothing when the GPU draws. Read once, when the face is built (XTM.WBSps.ca#110). |

The Tap writes a bottleneck to its log when it held 10 s, and its clearing when it was gone 10 s (area `computer`).
Thus the Logging bucket keeps a bottleneck that came and went, and a core that flaps each second gives two lines, not one
each second. BOTTLENECK and `bottlenecks[]` do not wait: they show each second.

Without the Tap, the module shows **NO TAP**. When the Tap cannot read the counters, it shows **CANNOT SEE**.

Windows has no load average: there the LOAD line is hidden, and the swap is not shown.

## API

`GET /api/computer`. The Tap reads the system's counters one time each second: Linux `/proc`, the Windows API or the
macOS Mach API. On other systems, `seen: false`.

| Field | Contents |
|---|---|
| `seen` | `true` when the counters are readable; else `false` and `why` |
| `machine` | `cpu`, `cores[]`, `load` (empty on Windows), `mem_total_mb`, `mem_used_mb`, `mem_pct`, `swap_used_mb` (`null` on Windows) |
| `tap` | `cpu`, `rss_mb`, `threads`: the sums of all the processes of the Tap; `groups` |
| `spread[]` | `name`, `cpu`, `threads`, `hottest`, `hottest_name` |
| `bottlenecks[]` | `key`, `what` |
| `history` | Five minutes, one point each second: `machine_cpu`, `tap_cpu`, `tap_rss_mb` |
| `pages[]` | The pages with a stream open to the Tap, the oldest first: `origin` (no IP address), `headless`, `open_s`, `since`, `streams` (open streams by kind). The Tap host adds it (`host/src/pages.rs`), not this crate: the host is the process that the pages connect to. A page is one tab: the XTM sends `page=<id>` on its flow and its meter stream. |

The module watches every process of a split Tap (Linux) for less than 2 % of a core: each second one read for each
process, and the threads of a fifth of the processes. Thus `spread[]` is the mean of the last five seconds there. A
process that is busy enough to have a hot thread has its threads read each second.

## Reuse it

- **In a Tap.** Call `wbs_computer::plug()`: it starts the reader and serves `GET /api/computer`.
- **In another Rust program.** Call `wbs_computer::start()` once, then read `wbs_computer::status()` as often as you want:
  the same JSON as the API. It then measures your program in place of the Tap. `group_of` adds threads up by module; its
  doc comment has an example that the test runs. The fault "running, nothing routed" has a meaning only in a Tap.
- **From other software.** Poll `GET /api/computer`, at most once a second: the values change no faster.
- **The face.** `ComputerModule` in `web/index.ts` gives one element (`el`) that polls only while it shows. It imports
  shared files of the XTM (`../../src/…`), so it builds inside it.

## Files

| File | Job |
|---|---|
| `module.json` | The card of the module: its board, this README and the checks read it |
| `rust/src/lib.rs` | The state, `GET /api/computer`, the thread groups and the start |
| `rust/src/sampler.rs` | The tick each second: the shares, the spread and the bottleneck rules |
| `rust/src/hold.rs` | The hold time of the bottleneck log: 10 s in, 10 s out |
| `rust/src/pipewire.rs` | Linux: once a minute, the scheduling policy of PipeWire's `pw-data-loop` (SCHED_OTHER = a bottleneck) |
| `rust/src/tap_rt.rs` | Linux: each 10 s, the scheduling policy of the Tap's 1 ms audio threads (router, coms, coms-line/pnl/stn, faders, stage, venue-, rack-, microcom-mix, aes67-tx); one SCHED_OTHER = the bottleneck `tap-rt` |
| `rust/src/proc.rs` | The Linux back end: the reads of the `/proc` counters |
| `rust/src/win.rs` | The Windows back end: the same counters from the Windows API |
| `rust/src/mac.rs` | The macOS back end: the same counters from the Mach and BSD API |
| `rust/src/none.rs` | The back end for other systems: it cannot read (`seen: false`) |
| `rust/src/plugin.rs` | The plugin for the Tap host: the route and the device |
| `rust/build.rs` | Writes the plugin's endpoint catalogue |
| `web/index.ts` | The face: the CM444 module, its poll and its paint |
| `web/computer.css` | The face's styles |
| `test/module-test.json` | The checks for `tools/module-test.mjs` (see [TEST.md](TEST.md)) |

## Licence

Licensed under the Apache License 2.0 (see LICENSE and NOTICE). © 2016 Tony Kuzub, contributor and maintainer.
