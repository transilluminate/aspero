#!/usr/bin/env python3
"""Terminal screenshots for the README, as SVGs, from real runs.

    scripts/readme-shots.py [name ...]

Runs each command in SHOTS under a pseudo-terminal (so aspero colours its
output and draws tables, as on a terminal) at a fixed width, and writes
docs/img/<name>.svg: a dark terminal window with the prompt and the output
in colour. It uses the `aspero` on the PATH and the live sources, so run
it before a release and commit the changed pictures with the release (the
README's text examples are checked against the CLI by
crates/cli/tests/docs.rs; these pictures are not).
"""
import fcntl
import html
import os
import pathlib
import pty
import re
import shlex
import struct
import subprocess
import sys
import termios
import unicodedata

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "img"
COLS = 100

# name: (command, lines to drop)
SHOTS = {
    "verified": ('aspero verify "Vaswani A et al. Attention is all you need. NeurIPS 2017. arXiv:1706.03762"', []),
    "mismatch": ('aspero verify "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015. doi:10.1038/nature14540"', []),
    "search": ('aspero search "sepsis fluid resuscitation" --limit 5', [r"^Next page:"]),
    "check": ("aspero check docs/examples/refs.bib", []),
}

FG = {"30": "#6e7681", "31": "#ff7b72", "32": "#7ee787", "33": "#e3b341", "34": "#79c0ff",
      "35": "#d2a8ff", "36": "#56d4dd", "37": "#e6edf3", "90": "#8b949e", "91": "#ffa198",
      "92": "#56d364", "93": "#f0c674", "94": "#a5d6ff", "95": "#e2c5ff", "96": "#b3f0ff"}
TEXT, BG, PROMPT = "#e6edf3", "#0d1117", "#8b949e"
CW, LH, FS, PAD = 8.0, 18, 13.2, 16  # char width, line height, font size, padding


def capture(command: str) -> str:
    """The command's stdout on a pseudo-terminal COLS wide (stderr, with
    progress lines and the OpenAlex spend, is left out of a picture)."""
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 60, COLS, 0, 0))
    child = subprocess.Popen(shlex.split(command), cwd=ROOT, stdin=subprocess.DEVNULL,
                             stdout=slave, stderr=subprocess.DEVNULL,
                             env={**os.environ, "COLUMNS": str(COLS)})
    os.close(slave)
    chunks = []
    while True:
        try:
            data = os.read(master, 65536)
        except OSError:  # EIO: the child closed its end
            break
        if not data:
            break
        chunks.append(data)
    child.wait()
    os.close(master)
    raw = b"".join(chunks).decode("utf-8", "replace")
    raw = re.sub(r"^.*\r(?!\n)", "", raw, flags=re.M)         # progress lines overwritten by \r
    return raw.replace("\x1b[K", "").replace("\r\n", "\n").replace("\r", "")


def width(s: str) -> int:
    return sum(2 if unicodedata.east_asian_width(c) in "WF" else 1 for c in s)


def spans(line: str):
    """(text, style) runs of one line, style a dict of fill/bold/dim."""
    style, out = {}, []
    for part in re.split(r"(\x1b\[[0-9;]*m)", line):
        m = re.fullmatch(r"\x1b\[([0-9;]*)m", part)
        if not m:
            if part:
                out.append((part, dict(style)))
            continue
        codes = m.group(1).split(";") if m.group(1) else ["0"]
        i = 0
        while i < len(codes):
            c = codes[i]
            if c in ("0", ""):
                style = {}
            elif c == "1":
                style["bold"] = True
            elif c == "2":
                style["dim"] = True
            elif c in ("22",):
                style.pop("bold", None), style.pop("dim", None)
            elif c == "39":
                style.pop("fill", None)
            elif c in FG:
                style["fill"] = FG[c]
            elif c == "38" and i + 2 < len(codes) and codes[i + 1] == "5":
                n = int(codes[i + 2])
                style["fill"] = FG.get(str(30 + n) if n < 8 else str(82 + n), TEXT)
                i += 2
            i += 1
    return out


def svg(command: str, output: str, drop) -> str:
    lines = [l for l in output.rstrip("\n").split("\n")
             if not any(re.search(p, re.sub(r"\x1b\[[0-9;]*m", "", l)) for p in drop)]
    plain = [re.sub(r"\x1b\[[0-9;]*m", "", l) for l in lines]
    cols = max([width("$ " + command)] + [width(p) for p in plain])
    w = int(cols * CW + 2 * PAD)
    top = 34
    h = int(top + (len(lines) + 1) * LH + PAD)
    rows = []

    def row(y, runs, n):
        # Each word pinned to its column and width, so neither a font's own
        # widths (box-drawing glyphs from a fallback font) nor how a viewer
        # treats spaces can misalign a table.
        col, tspans = 0, []
        for text, st in runs:
            attrs = [f'x="{PAD + col * CW:.1f}"', f'fill="{st.get("fill", TEXT)}"']
            if st.get("bold"):
                attrs.append('font-weight="bold"')
            if st.get("dim"):
                attrs.append('fill-opacity="0.65"')
            for m in re.finditer(r"\S+", text):
                at = col + width(text[:m.start()])
                chunk = m.group()
                tspans.append(f'<tspan x="{PAD + at * CW:.1f}" {" ".join(attrs[1:])} '
                              f'textLength="{width(chunk) * CW:.1f}" lengthAdjust="spacingAndGlyphs">'
                              f'{html.escape(chunk, quote=False)}</tspan>')
            col += width(text)
        if n:
            rows.append(f'<text y="{y}">{"".join(tspans)}</text>')

    y = top + LH - 4
    row(y, [("$ ", {"fill": PROMPT}), (command, {"bold": True})], width("$ " + command))
    for line, p in zip(lines, plain):
        y += LH
        row(y, spans(line), width(p))
    dots = "".join(f'<circle cx="{PAD + 6 + i * 18}" cy="17" r="5.5" fill="{c}"/>'
                   for i, c in enumerate(["#ff5f57", "#febc2e", "#28c840"]))
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" '
            f'role="img" aria-label="{html.escape(command)}">\n'
            f'<rect width="{w}" height="{h}" rx="8" fill="{BG}"/>{dots}\n'
            f'<g font-family="ui-monospace, SFMono-Regular, Menlo, Consolas, \'DejaVu Sans Mono\', monospace" '
            f'font-size="{FS}" xml:space="preserve" style="white-space:pre">\n' + "\n".join(rows) + "\n</g>\n</svg>\n")


def main(names):
    OUT.mkdir(parents=True, exist_ok=True)
    for name in names or SHOTS:
        command, drop = SHOTS[name]
        output = capture(command)
        if not output.strip():
            sys.exit(f"{name}: no output from {command}")
        (OUT / f"{name}.svg").write_text(svg(command, output, drop), encoding="utf-8")
        print(f"docs/img/{name}.svg")


if __name__ == "__main__":
    main(sys.argv[1:])
