/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The face of CM444 COMPUTER (DATA → ANALYZERS, after NIELSEN).
 *
 * Why: the user asked for it (user, 2026-12-12: "a computer module that is really a computer and process diagnosis.
 * how is the dsp load spread … cpu usage … ram usage … bottle necks").
 *
 * - The screen: five minutes of the machine's CPU (green), the Tap's CPU (yellow, 100 % = one core) and the Tap's
 *   memory (red).
 * - CORES: one bar for each core. The bar shows how busy the core is now.
 * - The lines: CPU · TAP CPU · RAM · TAP RAM · THREADS · LOAD · PAGES.
 * - PAGES: the pages connected to the Tap, how many are headless, and how long the oldest is open ("3 · 2 HEADLESS ·
 *   7 H"). The tooltip lists each page: its origin, headless or not, how long open, its streams. Red when a headless
 *   page is open 1 h or more: a test left it running (XTM.WBSps.ca#102). No IP addresses.
 * - SPREAD: the Tap's work by module (its threads by name), each a share of a core, the busiest first. A group is red
 *   when one of its threads holds most of a core (that work cannot spread).
 * - The alarm: a bottleneck now, in the yellow blinking dot matrix. The Tap also writes each bottleneck to its log
 *   (Logging).
 *
 * The face reads GET /api/computer one time each second, only while it shows.
 * Used by: the XTM's src/views/data-stream-view.ts (ComputerModule).
 */
import { ShownTimer } from '../../src/modules/visible-loop';
import { module } from '../../src/modules/wbs-module';
import { setDotAlarm } from '../../src/views/xtm/lib/dot-name';
import { registerApiHover } from '../../src/app/api-hover';
import { tapBase } from '../../src/core/tap-base';

/** The Tap's address. Why: the face polls the Tap's API. */
const DAEMON = tapBase();
/** The number of SPREAD rows. Why: the rows must fit the face's height; 8, not 9, since the PAGES line takes one row (#102). */
const SPREAD = 8;
/** A thread at this share of a core (%) shows red. Why: the same limit as THREAD_HOT in the Tap. */
const HOT = 85;

/** A headless page open this long (s) shows red. Why: a test page runs minutes; one open for an hour was forgotten (#102). */
const STALE_S = 3600;

/** One page connected to the Tap, as GET /api/computer gives it (Tap host/src/pages.rs). Why: the type of the reply. */
interface Page { origin: string; headless: boolean; open_s: number; since: string; streams: Record<string, number> }
/** One SPREAD group, as GET /api/computer gives it. Why: the type of the reply. */
interface Group { name: string; cpu: number; threads: number; hottest: number; hottest_name: string }
/** The reply of GET /api/computer. Why: the type of the reply. */
interface Computer {
  seen: boolean; why?: string;
  machine?: { cpu: number; cores: number[]; load: number[]; mem_total_mb: number; mem_used_mb: number; mem_pct: number; swap_used_mb: number | null };
  tap?: { cpu: number; rss_mb: number; threads: number; groups: number };
  spread?: Group[];
  bottlenecks?: { key: string; what: string }[];
  history?: { points: [number, number, number][] };
  /** Absent from a Tap older than #102: the PAGES line then hides. */
  pages?: Page[];
}

/** Escapes text for HTML. Why: thread names go into innerHTML. */
const esc = (v: unknown): string => String(v ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]!));
/** The lines: [id, label, title]. Why: the face draws one row for each, and the poll fills each by its id. */
const LINES: [string, string, string][] = [
  ['cpu', 'CPU', 'The whole machine: every core’s busy share, averaged'],
  ['tap', 'TAP CPU', 'The Tap’s own CPU (100 % = one core)'],
  ['ram', 'RAM', 'The machine’s memory in use (what is not available) of all of it'],
  ['rss', 'TAP RAM', 'The Tap’s own memory (resident)'],
  ['thr', 'THREADS', 'The Tap’s threads, and the modules they make up'],
  ['load', 'LOAD', 'The load average: 1, 5 and 15 minutes'],
  ['pages', 'PAGES', 'The pages connected to the Tap: how many, how many headless, how long the oldest is open'],
];

/** Gives a time in plain words: "40 S", "12 MIN", "7 H". Why: the PAGES line and its tooltip say how long a page is open. */
const age = (s: number): string => (s < 60 ? `${s} S` : s < 3600 ? `${Math.floor(s / 60)} MIN` : `${Math.floor(s / 3600)} H`);

/** Gives the PAGES line, its tooltip and whether it is red. Why: `paint` writes the line from it each second. */
export function pagesLine(pages: Page[]): { text: string; title: string; stale: boolean } {
  const headless = pages.filter((p) => p.headless);
  const oldest = Math.max(0, ...pages.map((p) => p.open_s));
  const text = pages.length ? `${pages.length}${headless.length ? ` · ${headless.length} HEADLESS` : ''} · ${age(oldest)}` : 'NONE';
  const title = pages.map((p) => `${p.origin}${p.headless ? ' (headless)' : ''}: open ${age(p.open_s).toLowerCase()}, since ${p.since}; ${Object.entries(p.streams).map(([k, n]) => (n > 1 ? `${k} ×${n}` : k)).join(', ')}`).join('\n');
  return { text, title: title || 'No page holds a stream to the Tap', stale: headless.some((p) => p.open_s >= STALE_S) };
}

/** Gives the HTML of the CM444 module. Why: ComputerModule builds its element from it. */
export const computerFace = (): string =>
  module({ model: 'CM444', does: 'COMPUTER', cls: 'cm444', attrs: { 'data-rack-units': 2, style: '--rack-units:2' },
    body: `<div class="cm444-alarm"></div>
      <canvas class="cm444-graph" width="300" height="110" title="Five minutes: the machine's CPU (green), the Tap's CPU (yellow, 100 % = one core), the Tap's memory (red, its own scale)"></canvas>
      <div class="cm444-cores" title="Each core, how busy now"></div>
      <div class="cm444-lines">${LINES.map(([id, l, t]) => `<div title="${t}"><b>${l}</b><span data-cm="${id}">--</span></div>`).join('')}</div>
      <div class="cm444-head">SPREAD</div>
      <div class="cm444-spread"></div>` });

/**
 * The CM444 module: its element, its poll and its paint.
 *
 * Why: data-stream-view.ts appends `el` to the ANALYZERS rack. The poll runs only while the module shows ("lazy off screen").
 */
export class ComputerModule {
  readonly el: HTMLElement;
  private timer = new ShownTimer(1000, () => void this.poll());
  private cells = new Map<string, HTMLElement>();
  private last: Computer | null = null;

  /** Builds the element, watches it for the poll, and registers the API hover. Why: one call gives a module that is ready. */
  constructor() {
    const t = document.createElement('template');
    t.innerHTML = computerFace().trim();
    this.el = t.content.firstElementChild as HTMLElement;
    this.el.querySelectorAll<HTMLElement>('[data-cm]').forEach((e) => this.cells.set(e.dataset.cm!, e));
    this.timer.watch(this.el);
    registerApiHover((e) => (this.el.contains(e) ? {
      module: 'CM444 COMPUTER', does: 'The computer the Tap runs on and how its load is spread', control: 'COMPUTER',
      value: this.last?.tap ? `${this.last.tap.cpu} % · ${this.last.tap.rss_mb} MB` : '--', range: '', method: 'GET', path: '/api/computer', read: '/api/computer',
    } : null));
  }

  /** Reads GET /api/computer and paints. Why: ShownTimer calls it each second while the module shows. */
  private async poll(): Promise<void> {
    let c: Computer | null = null;
    try {
      const r = await fetch(`${DAEMON}/api/computer`, { cache: 'no-store' });
      if (r.ok) c = await r.json();
    } catch { /* No Tap. */ }
    this.last = c;
    this.paint(c);
  }

  /** Writes a line's value only when it changed. Why: fewer DOM writes each second. */
  private set(id: string, v: string): void {
    const e = this.cells.get(id);
    if (e && e.textContent !== v) e.textContent = v;
  }

  /** Paints the alarm, the lines, the cores, the spread and the screen. Why: one paint for each reply (NO TAP when null). */
  private paint(c: Computer | null): void {
    const alarm = this.el.querySelector('.cm444-alarm');
    this.el.classList.toggle('ir-idle', !c?.seen);
    if (!c || !c.seen || !c.machine || !c.tap) {
      setDotAlarm(alarm, c ? 'CANNOT SEE' : 'NO TAP', 10);
      LINES.forEach(([id]) => this.set(id, '--'));
      return;
    }
    const m = c.machine, t = c.tap;
    const b = c.bottlenecks ?? [];
    setDotAlarm(alarm, b.length ? 'BOTTLENECK' : '', 10);
    alarm?.setAttribute('title', b.map((x) => x.what).join('\n'));
    this.set('cpu', `${m.cpu.toFixed(0)} % · ${m.cores.length} CORES`);
    this.set('tap', `${t.cpu.toFixed(0)} %`);
    this.set('ram', `${(m.mem_used_mb / 1024).toFixed(1)} / ${(m.mem_total_mb / 1024).toFixed(1)} GB${(m.swap_used_mb ?? 0) > 0 ? ` +${m.swap_used_mb} MB SWAP` : ''}`);
    this.set('rss', `${(t.rss_mb / 1024).toFixed(2)} GB`);
    this.set('thr', `${t.threads} · ${t.groups} MODULES`);
    this.set('load', m.load.map((x) => x.toFixed(1)).join(' '));
    // Windows has no load average: the Tap gives an empty list, and the LOAD line hides.
    const loadRow = this.cells.get('load')?.parentElement;
    if (loadRow) loadRow.hidden = m.load.length === 0;
    // The pages: an older Tap gives none, and the PAGES line hides.
    const pagesCell = this.cells.get('pages');
    if (pagesCell) {
      pagesCell.parentElement!.hidden = !c.pages;
      const pl = pagesLine(c.pages ?? []);
      this.set('pages', pl.text);
      pagesCell.parentElement!.title = pl.title;
      pagesCell.classList.toggle('hot', pl.stale);
    }
    // The cores.
    const cores = this.el.querySelector<HTMLElement>('.cm444-cores')!;
    if (cores.childElementCount !== m.cores.length) cores.innerHTML = m.cores.map((_, i) => `<i title="core ${i}"><b></b></i>`).join('');
    m.cores.forEach((p, i) => {
      const bar = cores.children[i]?.firstElementChild as HTMLElement | null;
      if (!bar) return;
      bar.style.height = `${Math.min(100, p)}%`;
      bar.classList.toggle('hot', p >= 95);
      (cores.children[i] as HTMLElement).title = `core ${i}: ${p.toFixed(0)} %`;
    });
    // The spread.
    const top = (c.spread ?? []).slice(0, SPREAD);
    const max = Math.max(100, ...top.map((g) => g.cpu));
    this.el.querySelector('.cm444-spread')!.innerHTML = top.map((g) => {
      const hot = g.hottest >= HOT;
      const title = `${g.name}: ${g.cpu.toFixed(1)} % of a core, ${g.threads} thread${g.threads > 1 ? 's' : ''}; the busiest ${g.hottest_name} ${g.hottest.toFixed(0)} %${hot ? ' — one thread holds most of a core: its work cannot spread' : ''}`;
      return `<div class="cm444-row${hot ? ' hot' : ''}" title="${esc(title)}"><span>${esc(g.name.toUpperCase())}</span><i><b style="width:${(100 * g.cpu / max).toFixed(1)}%"></b></i><em>${g.cpu.toFixed(0)}</em></div>`;
    }).join('');
    this.graph(c.history?.points ?? []);
  }

  /** Draws the five-minute screen: the Tap's memory (red), the Tap's CPU (yellow), the machine's CPU (green). Why: the screen shows the trend. */
  private graph(pts: [number, number, number][]): void {
    const cv = this.el.querySelector<HTMLCanvasElement>('.cm444-graph')!;
    const w = cv.clientWidth || 300, h = cv.clientHeight || 110, dpr = devicePixelRatio || 1;
    if (cv.width !== Math.round(w * dpr)) { cv.width = Math.round(w * dpr); cv.height = Math.round(h * dpr); }
    const g = cv.getContext('2d')!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    g.strokeStyle = 'rgba(255,255,255,0.12)';
    g.lineWidth = 1;
    for (const f of [0.25, 0.5, 0.75]) { g.beginPath(); g.moveTo(0, h * f); g.lineTo(w, h * f); g.stroke(); }
    if (pts.length < 2) return;
    const x = (i: number) => w - (pts.length - 1 - i) * (w / 299);
    const cpuMax = Math.max(100, ...pts.map((p) => p[1]));
    const rssMin = Math.min(...pts.map((p) => p[2])), rssMax = Math.max(...pts.map((p) => p[2]));
    const line = (col: string, y: (p: [number, number, number]) => number) => {
      g.strokeStyle = col; g.lineWidth = 1.5; g.beginPath();
      pts.forEach((p, i) => (i ? g.lineTo(x(i), y(p)) : g.moveTo(x(i), y(p))));
      g.stroke();
    };
    line('#ff3b2f', (p) => h - 4 - (h - 8) * (rssMax > rssMin ? (p[2] - rssMin) / (rssMax - rssMin) : 0.5));
    line('#facc15', (p) => h - (h * p[1]) / cpuMax);
    line('#4ade80', (p) => h - (h * p[0]) / 100);
  }
}
