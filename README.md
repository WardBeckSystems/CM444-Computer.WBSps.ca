# CM444 COMPUTER

The computer the Ward-Beck Audio Tap runs on, and how its load is spread: a module in the XTM's DATA → ANALYZERS rack,
after NIELSEN.

| On the face | What |
|---|---|
| the screen | five minutes: the machine's CPU (green), the Tap's CPU (yellow, 100 % = one core), the Tap's memory (red) |
| CORES | a bar a core, how busy each is now (red when pinned) |
| CPU · TAP CPU · RAM · TAP RAM · THREADS · LOAD | the machine and the Tap, now |
| SPREAD | the Tap's work by module: its threads grouped by name (`venue-hockey`, `rx3-aoip`, `http` …), each a share of a core; red when one thread holds most of a core (that work cannot spread) |
| BOTTLENECK | yellow blinking: a thread holding ≥ 85 % of a core, a core ≥ 95 %, memory ≥ 90 %, swap in use, or the Tap's memory still growing over five minutes |

Every bottleneck is written to the Tap's log when it starts and when it clears (`computer` area), so the Logging rack
keeps one that came and went.

## The Tap side (rust/, crate `wbs-computer`)

`GET /api/computer` — read once a second from the kernel's counters (Linux `/proc`; elsewhere `seen: false`):
`machine` (cpu, cores[], load, mem_total_mb, mem_used_mb, mem_pct, swap_used_mb), `tap` (cpu, rss_mb, threads,
groups), `spread[]` (name, cpu, threads, hottest, hottest_name), `bottlenecks[]` (key, what), `history` (five minutes,
a point a second: machine_cpu, tap_cpu, tap_rss_mb).

## Licence

Apache 2.0 (LICENSE, NOTICE). © 2016 Tony Kuzub, contributor and maintainer.
