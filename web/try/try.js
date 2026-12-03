// The "try aspero" terminal: a line editor on xterm.js that runs aspero's
// verify, lookup and search, compiled to WebAssembly (`just wasm` builds
// ./pkg). Everything stays in the page: the OpenAlex key, if one is typed,
// is read from its field for each command and never stored.
//
// "What it asked" shows each command's requests as they go: every fetch
// the page makes (with a clock on any still waiting) and aspero's own log,
// the lines `aspero -v` prints (each request, retry and call).

import init, { verify, lookup, search, setLog, clearCache, cacheSize } from './pkg/aspero_wasm.js';

// The log of the command running (or last run): its start and its rows.
const log = { started: 0, rows: [], running: false };

// The sources by host, to name each request.
const SOURCES = {
  'api.crossref.org': 'crossref',
  'api.datacite.org': 'datacite',
  'doi.org': 'doi.org',
  'www.ebi.ac.uk': 'europepmc',
  'openlibrary.org': 'openlibrary',
  'covers.openlibrary.org': 'openlibrary',
  'api.openalex.org': 'openalex',
  'export.arxiv.org': 'arxiv',
};

// A request's address as shown: no key or contact address.
function shown(url) {
  try {
    const u = new URL(url);
    for (const k of ['api_key', 'mailto', 'email']) u.searchParams.delete(k);
    return decodeURIComponent(u.host + u.pathname + u.search);
  } catch {
    return String(url);
  }
}

// Every fetch the page makes (aspero's included) goes into the log.
const pageFetch = window.fetch.bind(window);
window.fetch = (input, init) => {
  // Only a command's requests (not the page loading aspero itself).
  if (!log.running) return pageFetch(input, init);
  const url = typeof input === 'string' ? input : input?.url ?? String(input);
  let host = '';
  try { host = new URL(url).host; } catch {}
  const row = { at: performance.now(), source: SOURCES[host] ?? host, url: shown(url), end: null, result: '' };
  log.rows.push(row);
  render();
  return pageFetch(input, init).then(
    (resp) => { row.end = performance.now(); row.result = String(resp.status); render(); return resp; },
    (e) => { row.end = performance.now(); row.result = 'failed'; render(); throw e; },
  );
};

const PROMPT = '\x1b[1;34maspero\x1b[0m \x1b[2m$\x1b[0m ';
const dim = (s) => `\x1b[2m${s}\x1b[0m`;
const bold = (s) => `\x1b[1m${s}\x1b[0m`;
const red = (s) => `\x1b[31m${s}\x1b[0m`;

const HELP = [
  bold('Commands'),
  `  verify "<citation>"     does a citation refer to a real work, with matching details?`,
  `  lookup <id> [<id>…]     works by DOI, arXiv id, PMID, PMCID or ISBN`,
  `  search <words>          a keyword search (Crossref, or OpenAlex with a key)`,
  `  forget                  empty this tab's memory of answers`,
  `  help, clear`,
  '',
  bold('Options'),
  `  --json          the JSON the command line prints, instead of text`,
  `  --full          everything known`,
  `  --limit <n>     results per search`,
  `  --source <name> the source to search: crossref, datacite, europepmc, openlibrary, openalex`,
  `  --fresh         ask the sources again, past this tab's memory`,
  '',
  bold('Try'),
  `  verify "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444."`,
  `  lookup 10.1038/nature14539 arXiv:1706.03762`,
  `  search attention is all you need --limit 5`,
  '',
  dim("Each command asks the sources from your browser. Answers are kept in this tab's"),
  dim('memory until you reload or close it, so asking again is instant.'),
  dim('Editing: ⌥← ⌥→ by word, ⌘← ⌘→ to the ends (Ctrl and Home/End elsewhere), click to'),
  dim('place the cursor, ↑ ↓ for earlier commands.'),
].join('\n');

const term = new Terminal({
  convertEol: true,
  cursorBlink: true,
  fontFamily: 'ui-monospace, "SF Mono", Menlo, Consolas, monospace',
  fontSize: 14,
  scrollback: 5000,
  theme: {
    background: '#16181d',
    foreground: '#e6e6e3',
    cursor: '#e6e6e3',
    selectionBackground: '#3a4150',
    black: '#16181d',
    red: '#f07178',
    green: '#8fd18f',
    yellow: '#e6c07b',
    blue: '#82aaff',
    magenta: '#c792ea',
    cyan: '#89ddff',
    white: '#e6e6e3',
  },
});
const fit = new FitAddon.FitAddon();
term.loadAddon(fit);
term.open(document.getElementById('terminal'));
fit.fit();
window.addEventListener('resize', () => fit.fit());

const status = document.getElementById('status');
const keyField = document.getElementById('key');
const logSummary = document.getElementById('log-summary');
const logRows = document.getElementById('log-rows');

const secs = (ms) => `${(ms / 1000).toFixed(1)} s`;

function cell(text, cls) {
  const td = document.createElement('td');
  td.textContent = text;
  if (cls) td.className = cls;
  return td;
}

// Redraws the log and its summary: what answered, what's still waiting.
function render() {
  const now = performance.now();
  const fetches = log.rows.filter((r) => r.source !== undefined);
  const waiting = fetches.filter((r) => r.end === null);
  if (fetches.length === 0 && !log.running) {
    logSummary.textContent = log.rows.length
      ? "What it asked: nothing, all from this tab's memory"
      : 'What it asked';
  } else {
    const parts = [`${fetches.length - waiting.length} answered`];
    if (waiting.length) {
      parts.push('waiting on ' + waiting.map((r) => `${r.source} (${secs(now - r.at)})`).join(', '));
    }
    logSummary.textContent = `What it asked: ${parts.join(' · ')}`;
  }
  logRows.replaceChildren(...log.rows.map((r) => {
    const tr = document.createElement('tr');
    tr.append(cell(secs(r.at - log.started), 'at'));
    if (r.source === undefined) {
      tr.className = 'engine';
      const td = cell(r.line);
      td.colSpan = 3;
      tr.append(cell('aspero', 'who'), td);
    } else {
      const done = r.end === null
        ? `waiting ${secs(now - r.at)}`
        : `${r.result} in ${secs(r.end - r.at)}`;
      tr.className = r.end === null ? 'waiting' : (r.result.startsWith('2') ? '' : 'failed');
      const url = cell(r.url, 'url');
      url.title = r.url;
      tr.append(cell(r.source, 'who'), url, cell(done, 'done'));
    }
    return tr;
  }));
  if (status.dataset.command && log.running) {
    status.textContent = `Running ${status.dataset.command}… ${secs(now - log.started)}`;
  }
}

// A clock for anything still waiting.
setInterval(() => {
  if (log.running || log.rows.some((r) => r.end === null)) render();
}, 250);

let line = '';
let cursor = 0;
let busy = true;
const history = [];
let back = 0;

// The prompt's width on screen, without its colours.
const PROMPT_WIDTH = 'aspero $ '.length;
// The row the terminal's cursor was left in, counted from the prompt's
// row: a long line wraps, so redrawing starts that many rows up.
let drawnRow = 0;

// The row a position on the input sits in, counted from the prompt's
// row; `end` for the position just written, which stays at a full row's
// last column until the next character (the terminal's pending wrap).
function rowOf(at, end = false) {
  const cols = term.cols;
  return end && at > 0 && at % cols === 0 ? at / cols - 1 : Math.floor(at / cols);
}

// Redraws the line being edited, however many rows it wraps onto, and puts
// the cursor where it is.
function redraw() {
  const up = drawnRow;
  let out = (up ? `\x1b[${up}A` : '') + '\r\x1b[J' + PROMPT + line;
  const end = PROMPT_WIDTH + line.length;
  const at = PROMPT_WIDTH + cursor;
  if (at < end) {
    const rows = rowOf(end, true) - rowOf(at);
    const col = at % term.cols;
    out += (rows ? `\x1b[${rows}A` : '') + '\r' + (col ? `\x1b[${col}C` : '');
    drawnRow = rowOf(at);
  } else {
    drawnRow = rowOf(end, true);
  }
  term.write(out);
}

// Edits the line: `text` in place of what's between `from` and `to`, the
// cursor after it.
function edit(from, to, text = '') {
  line = line.slice(0, from) + text + line.slice(to);
  cursor = from + text.length;
  redraw();
}

function moveTo(at) {
  cursor = Math.max(0, Math.min(line.length, at));
  redraw();
}

// The start of the word before the cursor, and the end of the one after.
function wordLeft() {
  let i = cursor;
  while (i > 0 && line[i - 1] === ' ') i--;
  while (i > 0 && line[i - 1] !== ' ') i--;
  return i;
}
function wordRight() {
  let i = cursor;
  while (i < line.length && line[i] === ' ') i++;
  while (i < line.length && line[i] !== ' ') i++;
  return i;
}

// Leaves the line being edited: the cursor to its end, then a new line.
function leaveLine() {
  moveTo(line.length);
  term.write('\r\n');
}

function prompt() {
  line = '';
  cursor = 0;
  back = 0;
  term.write('\r\n' + PROMPT);
  drawnRow = 0;
}

// Shell-like words: spaces split, quotes group, a backslash escapes.
function words(text) {
  const out = [];
  let word = null;
  let quote = null;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quote) {
      if (c === quote) quote = null;
      else word += c;
    } else if (c === '"' || c === "'") {
      quote = c;
      word ??= '';
    } else if (c === '\\' && i + 1 < text.length) {
      word = (word ?? '') + text[++i];
    } else if (/\s/.test(c)) {
      if (word !== null) out.push(word);
      word = null;
    } else {
      word = (word ?? '') + c;
    }
  }
  if (word !== null) out.push(word);
  return out;
}

// A command's options and its other words.
function parse(args) {
  const options = { format: 'text' };
  const rest = [];
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === '--json') options.format = 'json';
    else if (a === '--full') options.full = true;
    else if (a === '--limit') options.limit = Number.parseInt(args[++i], 10);
    else if (a === '--source') options.source = args[++i];
    else if (a === '--fresh') options.fresh = true;
    else if (a.startsWith('--')) throw new Error(`unknown option ${a} (try help)`);
    else rest.push(a);
  }
  if (Number.isNaN(options.limit) || options.limit <= 0) {
    throw new Error('--limit needs a number above 0');
  }
  const key = keyField.value.trim();
  if (key) options.openalexKey = key;
  return { options, rest };
}

async function run(input) {
  let args = words(input);
  if (args[0] === 'aspero') args = args.slice(1);
  const [command, ...rest] = args;
  switch (command) {
    case undefined:
      return;
    case 'help':
      term.write(HELP + '\n');
      return;
    case 'clear':
      term.clear();
      return;
    case 'forget': {
      const kb = Math.round(cacheSize() / 1000);
      clearCache();
      term.write(`Forgot ${kb.toLocaleString()} KB of answers: the next commands ask the sources again.\n`);
      return;
    }
    case 'verify':
    case 'lookup':
    case 'search': {
      const { options, rest: text } = parse(rest);
      if (text.length === 0) throw new Error(`${command} needs ${command === 'lookup' ? 'an identifier' : 'some text'} (try help)`);
      const call = { verify, lookup, search }[command];
      log.started = performance.now();
      log.rows = [];
      log.running = true;
      status.dataset.command = command;
      render();
      let out;
      try {
        out = await call(text.join(' '), options);
      } finally {
        log.running = false;
        delete status.dataset.command;
      }
      term.write(out.endsWith('\n') ? out : out + '\n');
      const asked = log.rows.some((r) => r.source !== undefined);
      status.textContent = asked
        ? `${command} took ${secs(performance.now() - log.started)}.`
        : `${command} took ${secs(performance.now() - log.started)}, all from this tab's memory.`;
      render();
      return;
    }
    default:
      throw new Error(`unknown command ${command} (try help)`);
  }
}

async function enter() {
  const input = line.trim();
  leaveLine();
  if (input) {
    history.push(input);
    busy = true;
    try {
      await run(input);
    } catch (e) {
      term.write(red(`error: ${e?.message ?? e}`) + '\n');
      status.textContent = 'Ready.';
    }
    busy = false;
  }
  prompt();
}

const MAC = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);

// Keys with modifiers, as a text field takes them: ⌥ or Ctrl with ← → by
// word, ⌘ ← → or Home and End to the ends, ⌥ or Ctrl with ⌫ a word back,
// ⌘⌫ to the start, Delete forward. Anything else goes on to the terminal.
term.attachCustomKeyEventHandler((ev) => {
  if (ev.type !== 'keydown' || busy) return true;
  const word = MAC ? ev.altKey : ev.ctrlKey;
  const whole = MAC && ev.metaKey;
  let act = null;
  switch (ev.key) {
    case 'ArrowLeft':
      act = () => moveTo(whole ? 0 : word ? wordLeft() : cursor - 1);
      break;
    case 'ArrowRight':
      act = () => moveTo(whole ? line.length : word ? wordRight() : cursor + 1);
      break;
    case 'Home':
      act = () => moveTo(0);
      break;
    case 'End':
      act = () => moveTo(line.length);
      break;
    case 'Backspace':
      if (whole) act = () => edit(0, cursor);
      else if (word) act = () => edit(wordLeft(), cursor);
      break;
    case 'Delete':
      act = () => edit(cursor, word ? wordRight() : Math.min(line.length, cursor + 1));
      break;
  }
  if (!act) return true;
  ev.preventDefault();
  act();
  return false;
});

// A click on the line being edited puts the cursor there.
term.element.addEventListener('click', (ev) => {
  const buf = term.buffer.active;
  if (busy || term.hasSelection() || buf.viewportY !== buf.baseY) return;
  const screen = term.element.querySelector('.xterm-screen').getBoundingClientRect();
  const col = Math.floor((ev.clientX - screen.left) / (screen.width / term.cols));
  const row = Math.floor((ev.clientY - screen.top) / (screen.height / term.rows));
  const start = buf.cursorY - drawnRow;
  if (row < start || row > start + rowOf(PROMPT_WIDTH + line.length, true)) return;
  moveTo((row - start) * term.cols + col - PROMPT_WIDTH);
});

term.onData((data) => {
  if (busy) return;
  // A paste or a key: one at a time, a pasted line break as a space.
  if (data.length > 1 && !data.startsWith('\x1b')) {
    edit(cursor, cursor, data.replace(/\r\n|\r|\n/g, ' '));
    return;
  }
  switch (data) {
    case '\r':
      enter();
      return;
    case '\x7f': // backspace
      if (cursor > 0) edit(cursor - 1, cursor);
      return;
    case '\x03': // Ctrl+C
      moveTo(line.length);
      term.write('^C');
      prompt();
      return;
    case '\x0c': // Ctrl+L
      term.clear();
      term.write('\x1b[H\x1b[J');
      drawnRow = 0;
      redraw();
      return;
    case '\x1b[D':
      moveTo(cursor - 1);
      return;
    case '\x1b[C':
      moveTo(cursor + 1);
      return;
    case '\x1b[A':
    case '\x1b[B': {
      back = Math.max(0, Math.min(history.length, back + (data === '\x1b[A' ? 1 : -1)));
      const text = back ? history[history.length - back] : '';
      edit(0, line.length, text);
      return;
    }
    case '\x1bb': // ⌥← where the terminal sends it as Meta+b
      moveTo(wordLeft());
      return;
    case '\x1bf': // ⌥→, as Meta+f
      moveTo(wordRight());
      return;
    case '\x01': // Ctrl+A
      moveTo(0);
      return;
    case '\x05': // Ctrl+E
      moveTo(line.length);
      return;
    case '\x17': // Ctrl+W: the word before the cursor
      edit(wordLeft(), cursor);
      return;
    case '\x15': // Ctrl+U: everything before the cursor
      edit(0, cursor);
      return;
    case '\x0b': // Ctrl+K: everything after it
      edit(cursor, line.length);
      return;
    default:
      if (data >= ' ' && !data.startsWith('\x1b')) edit(cursor, cursor, data);
  }
});

term.write(bold('aspero') + ' in your browser. Type ' + bold('help') + ' for the commands.\n');
try {
  await init();
  setLog((line) => {
    log.rows.push({ at: performance.now(), line });
    render();
  });
  busy = false;
  status.textContent = 'Ready.';
  prompt();
  term.focus();
} catch (e) {
  term.write(red(`could not load aspero: ${e?.message ?? e}`) + '\n' + dim('Built? `just wasm` makes ./pkg.') + '\n');
  status.textContent = 'aspero could not load.';
}
