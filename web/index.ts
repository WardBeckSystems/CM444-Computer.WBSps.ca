/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The face of CM444 COMPUTER (DATA → ANALYZERS, after NIELSEN).
 *
 * Why: the user asked for it (user, 2026-12-12: "a computer module that is really a computer and process diagnosis.
 * how is the dsp load spread … cpu usage … ram usage … bottle necks").
 *
 * - The screen: five minutes of the machine's CPU (Central Processing Unit) time (green), the Tap's CPU (yellow, 100 % = one core) and the Tap's
 *   memory (red).
 * - CORES: one bar for each core. The bar shows how busy the core is now.
 * - The lines (RAM: Random Access Memory): CPU · TAP CPU · RAM · TAP RAM · THREADS · LOAD · PAGES.
 * - PAGES: the pages connected to the Tap, how many are headless, and how long the oldest is open ("3 · 2 HEADLESS ·
 *   7 H"). The tooltip lists each page: its origin, headless or not, how long open, its streams. Red when a headless
 *   page is open 1 hour or more: a test left it running (XTM.WBSps.ca#102). No IP (Internet Protocol) addresses.
 * - SPREAD: the Tap's work by module (its threads by name), each a share of a core, the busiest first. A group is red
 *   when one of its threads holds most of a core (that work cannot spread).
 * - The alarm: a bottleneck now, in the yellow blinking dot matrix. The Tap also writes each bottleneck to its log
 *   (Logging).
 * - DRAWING IN SOFTWARE: one line of the same yellow dot matrix when the page has no GPU (Graphics Processing Unit) WebGL2 (hardwareGl() false:
 *   Chrome with --disable-gpu or a blocklisted GPU draws with SwiftShader, and the screens cost 20–80 milliseconds a frame);
 *   nothing when the GPU draws (XTM.WBSps.ca#110, GPU audit 2.1). Set when the face is built, so it shows with the view.
 * - PROCESSES (a split Tap, WBS_PROCESSES=racks; during a rolling upgrade the head says ROLLING n LEFT): the SPREAD lists the Tap's processes in place of the thread groups,
 *   the busiest first: ward-beck-<name>, its share of a core, its process id (444nnn when the Tap could aim it), memory,
 *   threads and restarts in the tooltip. TAP CPU, TAP RAM and THREADS are the sums of all processes (user,
 *   2026-12-13: "Each turret and each panel and each NMOS (Networked Media Open Specifications) and each control should be a process there", "all names").
 *
 * The face reads GET /api/computer and GET /api/processes one time each second, only while it shows.
 * Used by: the XTM's (Ward-Beck XTM console) src/views/data-stream-view.ts (ComputerModule).
 */
import { ShownTimer } from '../../src/modules/visible-loop';
import { module } from '../../src/modules/wbs-module';
import { setDotAlarm } from '../../src/views/xtm/lib/dot-name';
import { hardwareGl } from '../../src/views/xtm/lib/gl-batch';
import { registerApiHover } from '../../src/app/api-hover';
import { tapBase } from '../../src/core/tap-base';

/** The Tap's address. Why: the face polls the Tap's API (Application Programming Interface). */
const DAEMON = tapBase();
/** The number of SPREAD rows. Why: the rows must fit the face's height; 8, not 9, since the PAGES line takes one row (#102). */
const SPREAD = 8;
/** A thread at this share of a core (%) shows red. Why: the same limit as THREAD_HOT in the Tap. */
const HOT = 85;
/** The software-drawing line. Why: "DRAWING IN SOFTWARE" fits one dot-matrix line (#110). */
const SOFT = 'DRAWING IN SOFTWARE: no GPU WebGL2, so the page draws with the CPU (start Chrome with the GPU on)';

/** A headless page open this long (seconds) shows red. Why: a test page runs minutes; one open for an hour was forgotten (#102). */
const STALE_SECONDS = 3600;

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

/** One process of a split Tap, as GET /api/processes gives it (Tap host/src/racks/forward.rs). Why: the type of the reply. */
export interface RackProcess {
  name: string; exe?: string; pid: number | null; pid_slot?: number | null; up: boolean; restarts?: number;
  last_exit?: string | null; plugins?: string[]; worker?: { kind: string; n: number } | null;
  version?: string; binary?: number; rolling?: boolean;
  /** A lazy worker that nobody wanted yet: no process by design (Tap host/racks.toml `lazy`, Tap#38). */
  asleep?: boolean;
  stats?: { cpu_pct: number | null; rss_kb: number | null; threads: number | null } | null;
}
/** The reply of GET /api/processes. Why: the type of the reply. */
export interface Processes {
  mode: string; supervisor: (RackProcess['stats'] & { pid?: number; binary?: number }) | null; racks: RackProcess[];
  roll?: { running: boolean; state: string; left: number; current?: { name: string } | null };
}

/** One row of the PROCESSES list. Why: `paint` draws the rows from it. */
export interface ProcessRow { name: string; cpu: number; title: string; down: boolean }

/**
 * Gives the rows of the PROCESSES list (the busiest first, a stopped process first of all) and the sums of all
 * processes with the supervisor: CPU (100 % = one core), resident memory (megabytes) and threads.
 * Why: in a split Tap each process does one job, so the list of processes is the spread of the load.
 */
export function processRows(processes: Processes): { rows: ProcessRow[]; cpu: number; rss_mb: number; threads: number } {
  const supervisor = processes.supervisor;
  let cpu = supervisor?.cpu_pct ?? 0, residentMegabytes = (supervisor?.rss_kb ?? 0) / 1024, threads = supervisor?.threads ?? 0;
  // An asleep process (a lazy one nobody wanted yet) is not a row: it has no process, and it is not down.
  const rows = processes.racks.filter((rack) => !rack.asleep).map((rack) => {
    const statistics = rack.stats;
    cpu += statistics?.cpu_pct ?? 0;
    residentMegabytes += (statistics?.rss_kb ?? 0) / 1024;
    threads += statistics?.threads ?? 0;
    const processIdText = rack.pid == null ? 'not running' : `PID ${rack.pid}${rack.pid_slot && rack.pid !== rack.pid_slot ? ` (slot ${rack.pid_slot})` : ''}`;
    const what = rack.worker ? `${rack.worker.kind} ${rack.worker.n}` : (rack.plugins ?? []).join(', ');
    const title = `${rack.exe ?? `ward-beck-${rack.name}`}: ${processIdText}; ${(statistics?.cpu_pct ?? 0).toFixed(1)} % of a core, ${((statistics?.rss_kb ?? 0) / 1024).toFixed(0)} MB, ${statistics?.threads ?? 0} threads; restarts ${rack.restarts ?? 0}${rack.last_exit ? ` (last: ${rack.last_exit})` : ''}${what ? `; ${what}` : ''}${rack.version ? `; version ${rack.version}` : ''}${processes.roll?.running && rack.binary && rack.binary !== supervisor?.binary ? ' (new binary)' : ''}`;
    return { name: rack.name, cpu: statistics?.cpu_pct ?? 0, title, down: !rack.up && !rack.rolling };
  });
  rows.sort((left, right) => Number(right.down) - Number(left.down) || right.cpu - left.cpu);
  return { rows, cpu, rss_mb: residentMegabytes, threads };
}

/** Escapes text for HTML (HyperText Markup Language). Why: thread names go into innerHTML. */
const escapeHtml = (value: unknown): string => String(value ?? '').replace(/[&<>"]/g, (character) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[character]!));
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

/** Gives a time in the face's short words: `40 S`, `12 MIN`, `7 H` (seconds, minutes, hours). Why: the PAGES line and its tooltip say how long a page is open. */
const age = (seconds: number): string => (seconds < 60 ? `${seconds} S` : seconds < 3600 ? `${Math.floor(seconds / 60)} MIN` : `${Math.floor(seconds / 3600)} H`);

/** Gives the PAGES line, its tooltip and whether it is red. Why: `paint` writes the line from it each second. */
export function pagesLine(pages: Page[]): { text: string; title: string; stale: boolean } {
  const headless = pages.filter((page) => page.headless);
  const oldest = Math.max(0, ...pages.map((page) => page.open_s));
  const text = pages.length ? `${pages.length}${headless.length ? ` · ${headless.length} HEADLESS` : ''} · ${age(oldest)}` : 'NONE';
  const title = pages.map((page) => `${page.origin}${page.headless ? ' (headless)' : ''}: open ${age(page.open_s).toLowerCase()}, since ${page.since}; ${Object.entries(page.streams).map(([stream, count]) => (count > 1 ? `${stream} ×${count}` : stream)).join(', ')}`).join('\n');
  return { text, title: title || 'No page holds a stream to the Tap', stale: headless.some((page) => page.open_s >= STALE_SECONDS) };
}

/** Gives the HTML of the CM444 module. Why: ComputerModule builds its element from it. */
export const computerFace = (): string =>
  module({ model: 'CM444', does: 'COMPUTER', cls: 'cm444', attrs: { 'data-rack-units': 2, style: '--rack-units:2' },
    body: `<div class="cm444-alarm"></div><div class="cm444-soft"></div>
      <canvas class="cm444-graph" width="300" height="110" title="Five minutes: the machine's CPU (green), the Tap's CPU (yellow, 100 % = one core), the Tap's memory (red, its own scale)"></canvas>
      <div class="cm444-cores" title="Each core, how busy now"></div>
      <div class="cm444-lines">${LINES.map(([id, label, title]) => `<div title="${title}"><b>${label}</b><span data-cm="${id}">--</span></div>`).join('')}</div>
      <div class="cm444-head" title="The Tap's work by module (one process for each job in a split Tap)">SPREAD</div>
      <div class="cm444-spread"></div>` });

/**
 * The CM444 module: its element, its poll and its paint.
 *
 * Why: data-stream-view.ts appends `el` (the element) to the ANALYZERS rack. The poll runs only while the module shows ("lazy off screen").
 */
export class ComputerModule {
  readonly el: HTMLElement;
  private timer = new ShownTimer(1000, () => void this.poll());
  private cells = new Map<string, HTMLElement>();
  private last: Computer | null = null;
  private procs: Processes | null = null;

  /** Builds the element, watches it for the poll, and registers the API hover. Why: one call gives a module that is ready. */
  constructor() {
    const template = document.createElement('template');
    template.innerHTML = computerFace().trim();
    this.el = template.content.firstElementChild as HTMLElement;
    this.el.querySelectorAll<HTMLElement>('[data-cm]').forEach((cell) => this.cells.set(cell.dataset.cm!, cell));
    this.timer.watch(this.el);
    if (!hardwareGl()) setDotAlarm(this.el.querySelector('.cm444-soft'), SOFT, SOFT.indexOf(':'));
    registerApiHover((target) => (this.el.contains(target) ? {
      module: 'CM444 COMPUTER', does: 'The computer the Tap runs on and how its load is spread', control: 'COMPUTER',
      value: this.last?.tap ? `${this.last.tap.cpu} % · ${this.last.tap.rss_mb} MB` : '--', range: '', method: 'GET', path: '/api/computer', read: '/api/computer',
    } : null));
  }

  /** Reads GET /api/computer and paints. Why: ShownTimer calls it each second while the module shows. */
  private async poll(): Promise<void> {
    let computer: Computer | null = null;
    let processes: Processes | null = null;
    const read = async <Reply>(path: string): Promise<Reply | null> => {
      try {
        const response = await fetch(`${DAEMON}${path}`, { cache: 'no-store' });
        return response.ok ? ((await response.json()) as Reply) : null;
      } catch { return null; /* No Tap. */ }
    };
    [computer, processes] = await Promise.all([read<Computer>('/api/computer'), read<Processes>('/api/processes')]);
    this.last = computer;
    this.procs = processes?.mode === 'racks' ? processes : null;
    this.paint(computer);
  }

  /** Writes a line's value only when it changed. Why: fewer DOM (Document Object Model) writes each second. */
  private set(id: string, value: string): void {
    const cell = this.cells.get(id);
    if (cell && cell.textContent !== value) cell.textContent = value;
  }

  /** Paints the alarm, the lines, the cores, the spread and the screen. Why: one paint for each reply (NO TAP when null). */
  private paint(computer: Computer | null): void {
    const alarm = this.el.querySelector('.cm444-alarm');
    this.el.classList.toggle('ir-idle', !computer?.seen);
    if (!computer || !computer.seen || !computer.machine || !computer.tap) {
      setDotAlarm(alarm, computer ? 'CANNOT SEE' : 'NO TAP', 10);
      LINES.forEach(([id]) => this.set(id, '--'));
      return;
    }
    const machine = computer.machine, tap = computer.tap;
    const bottlenecks = computer.bottlenecks ?? [];
    setDotAlarm(alarm, bottlenecks.length ? 'BOTTLENECK' : '', 10);
    alarm?.setAttribute('title', bottlenecks.map((bottleneck) => bottleneck.what).join('\n'));
    this.set('cpu', `${machine.cpu.toFixed(0)} % · ${machine.cores.length} CORES`);
    this.set('tap', `${tap.cpu.toFixed(0)} %`);
    this.set('ram', `${(machine.mem_used_mb / 1024).toFixed(1)} / ${(machine.mem_total_mb / 1024).toFixed(1)} GB${(machine.swap_used_mb ?? 0) > 0 ? ` +${machine.swap_used_mb} MB SWAP` : ''}`);
    this.set('rss', `${(tap.rss_mb / 1024).toFixed(2)} GB`);
    this.set('thr', `${tap.threads} · ${tap.groups} MODULES`);
    this.set('load', machine.load.map((average) => average.toFixed(1)).join(' '));
    // Windows has no load average: the Tap gives an empty list, and the LOAD line hides.
    const loadRow = this.cells.get('load')?.parentElement;
    if (loadRow) loadRow.hidden = machine.load.length === 0;
    // The pages: an older Tap gives none, and the PAGES line hides.
    const pagesCell = this.cells.get('pages');
    if (pagesCell) {
      pagesCell.parentElement!.hidden = !computer.pages;
      const pages = pagesLine(computer.pages ?? []);
      this.set('pages', pages.text);
      pagesCell.parentElement!.title = pages.title;
      pagesCell.classList.toggle('hot', pages.stale);
    }
    // The cores.
    const cores = this.el.querySelector<HTMLElement>('.cm444-cores')!;
    if (cores.childElementCount !== machine.cores.length) cores.innerHTML = machine.cores.map((_, coreIndex) => `<i title="core ${coreIndex}"><b></b></i>`).join('');
    machine.cores.forEach((percent, coreIndex) => {
      const bar = cores.children[coreIndex]?.firstElementChild as HTMLElement | null;
      if (!bar) return;
      bar.style.height = `${Math.min(100, percent)}%`;
      bar.classList.toggle('hot', percent >= 95);
      (cores.children[coreIndex] as HTMLElement).title = `core ${coreIndex}: ${percent.toFixed(0)} %`;
    });
    // A split Tap: the processes are the spread, and the Tap's lines are their sums.
    const head = this.el.querySelector<HTMLElement>('.cm444-head')!;
    if (this.procs) {
      const processSums = processRows(this.procs);
      this.set('tap', `${processSums.cpu.toFixed(0)} %`);
      this.set('rss', `${(processSums.rss_mb / 1024).toFixed(2)} GB`);
      this.set('thr', `${processSums.threads} · ${this.procs.racks.length + 1} PROCESSES`);
      const headText = this.procs.roll?.running ? `ROLLING ${this.procs.roll.left + 1} LEFT` : 'PROCESSES';
      if (head.textContent !== headText) head.textContent = headText;
      const shown = processSums.rows.slice(0, SPREAD);
      const processMaximum = Math.max(100, ...shown.map((row) => row.cpu));
      this.el.querySelector('.cm444-spread')!.innerHTML = shown.map((row) => {
        const hot = row.down || row.cpu >= HOT;
        return `<div class="cm444-row${hot ? ' hot' : ''}" title="${escapeHtml(row.title)}"><span>${escapeHtml(row.name.toUpperCase())}</span><i><b style="width:${(100 * row.cpu / processMaximum).toFixed(1)}%"></b></i><em>${row.down ? 'OFF' : row.cpu.toFixed(0)}</em></div>`;
      }).join('');
      this.graph(computer.history?.points ?? []);
      return;
    }
    if (head.textContent !== 'SPREAD') head.textContent = 'SPREAD';
    // The spread.
    const top = (computer.spread ?? []).slice(0, SPREAD);
    const spreadMaximum = Math.max(100, ...top.map((group) => group.cpu));
    this.el.querySelector('.cm444-spread')!.innerHTML = top.map((group) => {
      const hot = group.hottest >= HOT;
      const title = `${group.name}: ${group.cpu.toFixed(1)} % of a core, ${group.threads} thread${group.threads > 1 ? 's' : ''}; the busiest ${group.hottest_name} ${group.hottest.toFixed(0)} %${hot ? ' — one thread holds most of a core: its work cannot spread' : ''}`;
      return `<div class="cm444-row${hot ? ' hot' : ''}" title="${escapeHtml(title)}"><span>${escapeHtml(group.name.toUpperCase())}</span><i><b style="width:${(100 * group.cpu / spreadMaximum).toFixed(1)}%"></b></i><em>${group.cpu.toFixed(0)}</em></div>`;
    }).join('');
    this.graph(computer.history?.points ?? []);
  }

  /** Draws the five-minute screen: the Tap's memory (red), the Tap's CPU (yellow), the machine's CPU (green). Why: the screen shows the trend. */
  private graph(points: [number, number, number][]): void {
    const canvas = this.el.querySelector<HTMLCanvasElement>('.cm444-graph')!;
    const width = canvas.clientWidth || 300, height = canvas.clientHeight || 110, pixelRatio = devicePixelRatio || 1;
    if (canvas.width !== Math.round(width * pixelRatio)) { canvas.width = Math.round(width * pixelRatio); canvas.height = Math.round(height * pixelRatio); }
    const context = canvas.getContext('2d')!;
    context.setTransform(pixelRatio, 0, 0, pixelRatio, 0, 0);
    context.clearRect(0, 0, width, height);
    context.strokeStyle = 'rgba(255,255,255,0.12)';
    context.lineWidth = 1;
    for (const fraction of [0.25, 0.5, 0.75]) { context.beginPath(); context.moveTo(0, height * fraction); context.lineTo(width, height * fraction); context.stroke(); }
    if (points.length < 2) return;
    const horizontalPosition = (pointIndex: number) => width - (points.length - 1 - pointIndex) * (width / 299);
    const cpuMaximum = Math.max(100, ...points.map((point) => point[1]));
    const memoryMinimum = Math.min(...points.map((point) => point[2])), memoryMaximum = Math.max(...points.map((point) => point[2]));
    const line = (colour: string, verticalPosition: (point: [number, number, number]) => number) => {
      context.strokeStyle = colour; context.lineWidth = 1.5; context.beginPath();
      points.forEach((point, pointIndex) => (pointIndex ? context.lineTo(horizontalPosition(pointIndex), verticalPosition(point)) : context.moveTo(horizontalPosition(pointIndex), verticalPosition(point))));
      context.stroke();
    };
    line('#ff3b2f', (point) => height - 4 - (height - 8) * (memoryMaximum > memoryMinimum ? (point[2] - memoryMinimum) / (memoryMaximum - memoryMinimum) : 0.5));
    line('#facc15', (point) => height - (height * point[1]) / cpuMaximum);
    line('#4ade80', (point) => height - (height * point[0]) / 100);
  }
}
