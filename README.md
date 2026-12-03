# aspero

**Is that reference real? aspero checks.**

Give it a citation, a reference list or a Word document. aspero looks each
reference up in the open scholarly databases and tells you whether it's
real, and whether its DOI, title, authors and year belong together.

![aspero catching a DOI that points at a different paper](docs/img/mismatch.svg)

The DOI in that citation belongs to another paper. aspero says so, names
the paper the citation really describes, and gives its correct DOI.

## Install

```sh
brew install transilluminate/tap/aspero
```

That's all it needs. Other ways to install, and two optional settings, are
in the [advanced guide](docs/advanced.md#install).

## Check a citation

Paste it as it's written, in any style:

![aspero verifying "Attention is all you need"](docs/img/verified.svg)

Every citation gets one of four verdicts:

| | Verdict | What it means |
|---|---|---|
| ✅ | **verified** | It's real, and the details match |
| 🟡 | **plausible** | It looks like this work, but something differs: check it |
| ❌ | **mismatch** | The DOI belongs to another work, or doesn't exist. The right work is named |
| ❓ | **not found** | Nothing matches. It may be invented |

## Search

```sh
aspero search "sepsis fluid resuscitation" --limit 5
```

![a table of five search results with authors, year, citations and DOI](docs/img/search.svg)

Narrow it down with `--author`, `--title`, `--year 2020..` or
`--sort most-cited`.

## Check your files

A whole reference list at once, from BibTeX, RIS, CSL-JSON, or the Zotero
and Mendeley citations in a Word document:

```sh
aspero check refs.bib
aspero check thesis.ris
aspero check paper.docx
```

![a table checking three references: one verified, one with a DOI to add and a year to fix, one not found](docs/img/check.svg)

A reference list copied from a PDF or a web page works too:

```sh
pbpaste | aspero verify --split -
```

And to find out which paper a PDF is, from its first page. `pdftotext` comes with
[Poppler](https://poppler.freedesktop.org): `brew install poppler` on a Mac, or
`apt install poppler-utils` on Debian and Ubuntu.

```sh
pdftotext -l 1 paper.pdf - | aspero identify
```

## Cite it

```sh
aspero lookup --style apa 10.1038/nature14539
```

```console
LeCun, Y., Bengio, Y., & Hinton, G. E. (2015). Deep learning. Nature, 521(7553), 436–444. https://doi.org/10.1038/nature14539
```

`--style vancouver`, `harvard` and the rest (`aspero styles` lists them),
or `--format bibtex`, `ris` or `csl-json` for your reference manager.

## A verdict looks wrong?

Add `--report` and aspero prints a link to a pre-filled issue. Nothing is
sent unless you open it and press submit:

```sh
aspero verify --report "Smith J. A paper it got wrong. 2020"
```

Anything else that looks off is welcome as a
[bug report](https://github.com/transilluminate/aspero/issues/new?template=bug.yml).
How the verdicts are tested: [docs/accuracy.md](docs/accuracy.md).

## For AI agents

Models recall DOIs from memory and often get them wrong. aspero gives an
agent tools to check:

```sh
claude mcp add aspero -- aspero mcp
```

[docs/llm.md](docs/llm.md) is written for the model: the tools, the JSON,
what each verdict should make it do, and the costs.

## Try it in a browser

**[transilluminate.org/aspero](https://transilluminate.org/aspero/)** runs aspero as
WebAssembly in a web page, with no server: a terminal where `verify`,
`lookup` and `search` ask the sources straight from your browser. "What
it asked", under the terminal, shows each request as it happens, and
answers are kept in the tab's memory until you reload it.

To run it from a clone of this repository:

```sh
rustup target add wasm32-unknown-unknown
just wasm   # says which wasm-bindgen-cli to install, if it's missing
just try    # then open http://localhost:8000
```

## More

- [Advanced guide](docs/advanced.md): every command, output formats,
  settings, caching and the OpenAlex budget
- [For agents and scripts](docs/llm.md): tools, JSON, reason codes, exit
  codes
- [Accuracy](docs/accuracy.md): how verdicts are measured, and the results
- [Embedding aspero](docs/embedding.md): the Rust crates, Swift bindings,
  and an MCP server inside an app
- [DESIGN.md](DESIGN.md): how it works inside

## Licence

MIT OR Apache-2.0, at your option. The bundled citation styles are from
the Citation Style Language project, under CC BY-SA 3.0 (`aspero styles
--credits`). Third-party crates keep their own licences (`aspero
licences`).
