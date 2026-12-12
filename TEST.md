# Test: CM444 COMPUTER

## Automated

From the XTM ([XTM.WBSps.ca](https://github.com/WardBeckSystems/XTM.WBSps.ca)):

```sh
node tools/module-test.mjs Computer.WBSps.ca
```

It runs [test/module-test.json](test/module-test.json): `cargo test -p wbs-computer` (thread names grouped, a /proc
stat line read, a second sampled), the XTM headless on DATA, and `GET /api/computer` when the Tap answers.

## By hand

1. DATA → ANALYZERS, the page with NIELSEN: CM444 after it. No alarm; CPU, RAM, the cores and SPREAD move each second.
2. `stress-ng --cpu 1` (or any busy loop) pins a core: its bar goes red, BOTTLENECK blinks, the Tap's log says
   `bottleneck: core n pinned`; stop it and the log says `bottleneck cleared`.
3. The screen draws five minutes, never more.
