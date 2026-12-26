# Test: CM444 COMPUTER

## Automated test

From a clone of this repository alone: `node test/run.mjs` (it fetches the shell that
[module-interface.json](module-interface.json) names and writes `test/results/`; the guide is "Test a module" in the XTM's
[docs/SDK.md](https://github.com/WardBeckSystems/XTM.WBSps.ca/blob/main/docs/SDK.md#test-a-module)).

Run this command in the XTM ([XTM.WBSps.ca](https://github.com/WardBeckSystems/XTM.WBSps.ca)):

```sh
node tools/module-test.mjs Computer.WBSps.ca
```

The command uses [test/module-test.json](test/module-test.json). It checks these items:

| Check | What it checks |
|---|---|
| `cargo test -p wbs-computer` | Thread names in groups (numbered copies are one group). The ticks of a /proc stat line. The back end of this system reads the cores, the memory and the named threads. One second sampled. A hot thread and memory that grows 20 % in five minutes, in a split Tap (the process is named) and in one process. The "running, nothing routed" fault: no ROUTER output with an input, the line names the busiest processes. The hold time of the bottleneck log. The real-time checks of PipeWire and of the Tap's audio threads. The one device, `computer`, with no flow. |
| The XTM, headless, on DATA | One `.cm444` module |
| `GET /api/computer` (only when the Tap answers) | The key `seen` |

## Test by hand

1. Open DATA → ANALYZERS, the page with NIELSEN. Make sure that CM444 is after it. Make sure that no alarm shows, and
   that CPU, RAM, the cores and SPREAD change each second.
2. Run `stress-ng --cpu 1` (or a busy loop) to pin a core. Make sure that its bar goes red, BOTTLENECK blinks, and the
   Tap's log says `bottleneck: core n pinned` after 10 s.
3. Stop the load. Make sure that the log says `bottleneck cleared` after 10 s.
4. With no route on the ROUTER, make the Tap busy (for example the same busy loop inside a module, or an older Tap
   build): when the Tap takes 20 % of a core or more for 10 s, the bottleneck says `running, nothing routed: the Tap
   takes n % of a core with no route (most: …)`. Route one input: the line goes (Ward-Beck-Audio-Tap#38).
5. Make sure that the screen draws five minutes, not more.
6. A split Tap (`WBS_PROCESSES=racks`): make sure that the head says PROCESSES, that the rows are the busiest
   processes (TURRET-3, ENGINE, …), and that the tooltip of a row gives ward-beck-<name>, its PID (444nnn when the
   binary has cap_checkpoint_restore), memory, threads and restarts. `kill -9` one turret process: make sure that its
   restarts count goes up in the tooltip. TAP CPU, TAP RAM and THREADS are the sums of all processes.
7. Linux: `chrt -p $(pgrep -xo pipewire)`. When it says SCHED_OTHER, `curl localhost:8467/api/computer` lists the
   bottleneck `pipewire-rt` ("PipeWire not real-time: add the user to the pipewire group and log in again") within a
   minute of the Tap's start. Add the user to the group (`sudo usermod -aG pipewire $USER`), log in again, and make
   sure that `chrt` says SCHED_FIFO and that the bottleneck is gone.
8. Linux, the Tap's own audio threads (Ward-Beck-Audio-Tap#34): `for t in /proc/$(pgrep -xo ward-beck-audio)/task/*; do
   echo "$(cat $t/comm) $(awk '{print $41}' $t/stat)"; done | grep -E '^(router|coms|faders|stage|rack-|venue-)'`.
   Policy 1 (FIFO, an `rtprio` limit) or 2 (RR, rtkit) on each: no `tap-rt` in `/api/computer`. Start a test Tap with
   `WBS_RT=fifo` and no `rtprio` limit (or `WBS_RT=off`): policy 0, its log says `real-time refused: …` once, and
   `/api/computer` lists `tap-rt` within 10 s.
9. Open the XTM in a headless Chrome (`google-chrome --headless=new http://localhost:8467/`). Make sure that
   `curl -s localhost:8467/api/computer | jq .pages` lists it with `"headless": true` and its `open_s`, and that the
   PAGES line says `HEADLESS` and the oldest age. Close the headless Chrome: the page leaves the list.
10. On a Windows and on a macOS Tap: `curl localhost:8467/api/computer` gives `seen: true`, a list of cores and named
   thread groups. On Windows, the LOAD line is hidden.
11. Start Chrome with `--disable-gpu` and open DATA → ANALYZERS, the page with CM444: make sure that one line DRAWING IN
   SOFTWARE blinks within 1 s. In a Chrome that draws on the GPU (chrome://gpu: WebGL2 hardware accelerated) no such
   line shows.

To measure the module's own CPU on a split Tap that runs (it must stay under 2 % of a core; it only reads `/proc`), in
the Tap's repo: `WBS_TEST_SUPERVISOR=$(pgrep -xo wb-supervisor) cargo test -p wbs-computer -- --ignored --nocapture`.
It also prints the sums and the bottlenecks. `WBS_TEST_SECONDS=305` is long enough to see memory that grows.

To check that the back ends compile on Linux: `cargo clippy -p wbs-computer --target x86_64-pc-windows-gnu` and
`cargo clippy -p wbs-computer --target aarch64-apple-darwin`.

Last test by hand: no record.

## Test this repository alone

A clone of this repository is enough: the shared crates come from git.

```sh
cargo test --locked --manifest-path rust/Cargo.toml
```
