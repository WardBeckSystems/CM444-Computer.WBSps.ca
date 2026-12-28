# Block diagrams: Computer.WBSps.ca

Written from `blocks.json` by `tools/block_diagrams.py`; do not edit by hand. Solid lines: audio or data. Dotted lines: side chain or control.

## CM444 Computer

Read from: [rust/src/lib.rs](rust/src/lib.rs), [rust/src/sampler.rs](rust/src/sampler.rs), [rust/src/plugin.rs](rust/src/plugin.rs), [module.json](module.json)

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

| Block | Role | What it does | Parameters |
|---|---|---|---|
| SYSTEM COUNTERS | input | Linux /proc, the Windows API or the macOS Mach API; other systems report that they cannot see | – |
| TAP PROCESSES | processor | list read each 10 s; CPU and memory of each process each second; threads of a fifth of them each second, busy ones always | – |
| ONE SECOND TICK | processor | busy share of each core, memory and swap, load average (not on Windows), CPU and memory of the Tap | – |
| THREAD GROUPS | processor | numbered thread copies counted as one group; sorted by share of a core | – |
| BOTTLENECK RULES | detector | thread 85 %, core 95 %, memory 90 %, swap over 256 MB, memory up over 1/8 in five minutes | – |
| LINUX CHECKS | detector | PipeWire real time once a minute; Tap audio threads and running-with-nothing-routed each 10 s | – |
| LOG HOLD | delay | a bottleneck is logged after 10 s present and cleared after 10 s gone | – |
| TAP LOG | output | warning at the start of a bottleneck, information when it clears | – |
| STATE AND HISTORY | store | last tick and 300 points, one each second | – |
| GET /api/computer | output | read by the CM444 face; the live bottleneck list does not wait for the log hold | – |
