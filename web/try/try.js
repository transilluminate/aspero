// The "try aspero" terminal: a line editor on xterm.js that runs aspero's
// verify, lookup and search, compiled to WebAssembly (`just wasm` builds
// ./pkg). Everything stays in the page: the OpenAlex key, if one is typed,
// is read from its field for each command and never stored.

import init, { verify, lookup, search } from './pkg/aspero_wasm.js';

const PROMPT = '\x1b[1;34maspero\x1b[0m \x1b[2m$\x1b[0m ';
const dim = (s) => `\x1b[2m${s}\x1b[0m`;
const bold = (s) => `\x1b[1m${s}\x1b[0m`;
const red = (s) => `\x1b[31m${s}\x1b[0m`;

const HELP = [
  bold('Commands'),
  `  verify "<citation>"     does a citation refer to a real work, with matching details?`,
  `  lookup <id> [<id>…]     works by DOI, arXiv id, PMID, PMCID or ISBN`,
  `  search <words>          a keyword search (Crossref, or OpenAlex with a key)`,
  `  help, clear`,
  '',
  bold('Options'),
  `  --json          the JSON the command line prints, instead of text`,
  `  --full          everything known`,
  `  --limit <n>     results per search`,
  `  --source <name> the source to search: crossref, datacite, europepmc, openlibrary, openalex`,
  '',
  bold('Try'),
  `  verify "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444."`,
  `  lookup 10.1038/nature14539 arXiv:1706.03762`,
  `  search attention is all you need --limit 5`,
  '',
  dim('Each command asks the sources live, from your browser; nothing is cached.'),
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

let line = '';
let cursor = 0;
let busy = true;
const history = [];
let back = 0;

// Redraws the line being edited, the cursor where it is.
function redraw() {
  term.write('\r\x1b[2K' + PROMPT + line);
  const left = line.length - cursor;
  if (left > 0) term.write(`\x1b[${left}D`);
}

function prompt() {
  line = '';
  cursor = 0;
  back = 0;
  term.write('\r\n' + PROMPT);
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
    case 'verify':
    case 'lookup':
    case 'search': {
      const { options, rest: text } = parse(rest);
      if (text.length === 0) throw new Error(`${command} needs ${command === 'lookup' ? 'an identifier' : 'some text'} (try help)`);
      const call = { verify, lookup, search }[command];
      const started = performance.now();
      status.textContent = `Running ${command}…`;
      const out = await call(text.join(' '), options);
      term.write(out.endsWith('\n') ? out : out + '\n');
      const seconds = ((performance.now() - started) / 1000).toFixed(1);
      status.textContent = `${command} took ${seconds} s.`;
      return;
    }
    default:
      throw new Error(`unknown command ${command} (try help)`);
  }
}

async function enter() {
  const input = line.trim();
  term.write('\r\n');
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

term.onData((data) => {
  if (busy) return;
  // A paste or a key: one at a time, a pasted line break as a space.
  if (data.length > 1 && !data.startsWith('\x1b')) {
    const text = data.replace(/\r\n|\r|\n/g, ' ');
    line = line.slice(0, cursor) + text + line.slice(cursor);
    cursor += text.length;
    redraw();
    return;
  }
  switch (data) {
    case '\r':
      enter();
      return;
    case '\x7f': // backspace
      if (cursor > 0) {
        line = line.slice(0, cursor - 1) + line.slice(cursor);
        cursor -= 1;
        redraw();
      }
      return;
    case '\x03': // Ctrl+C
      term.write('^C');
      prompt();
      return;
    case '\x0c': // Ctrl+L
      term.clear();
      redraw();
      return;
    case '\x1b[D':
      if (cursor > 0) { cursor -= 1; term.write(data); }
      return;
    case '\x1b[C':
      if (cursor < line.length) { cursor += 1; term.write(data); }
      return;
    case '\x1b[A':
    case '\x1b[B': {
      back = Math.max(0, Math.min(history.length, back + (data === '\x1b[A' ? 1 : -1)));
      line = back ? history[history.length - back] : '';
      cursor = line.length;
      redraw();
      return;
    }
    case '\x01': // Ctrl+A
      cursor = 0;
      redraw();
      return;
    case '\x05': // Ctrl+E
      cursor = line.length;
      redraw();
      return;
    default:
      if (data >= ' ' && !data.startsWith('\x1b')) {
        line = line.slice(0, cursor) + data + line.slice(cursor);
        cursor += data.length;
        redraw();
      }
  }
});

term.write(bold('aspero') + ' in your browser. Type ' + bold('help') + ' for the commands.\n');
try {
  await init();
  busy = false;
  status.textContent = 'Ready.';
  prompt();
  term.focus();
} catch (e) {
  term.write(red(`could not load aspero: ${e?.message ?? e}`) + '\n' + dim('Built? `just wasm` makes ./pkg.') + '\n');
  status.textContent = 'aspero could not load.';
}
