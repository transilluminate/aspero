# aspero

**Check that a reference is real, and that its details are right.**

aspero looks citations up in the open scholarly databases (OpenAlex,
Crossref, DataCite, doi.org, Europe PMC and Open Library). It tells you
whether each one exists and whether its DOI, title, authors and year
belong together. It catches invented papers, DOIs pointing at the wrong
work, wrong years and retracted papers. It suggests the right DOI.

```console
$ aspero verify "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015. doi:10.1038/nature14540"
MISMATCH  LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015. doi:10.1038/nature14540
  doi:10.1038/nature14540 is another work, "Reinforcement learning improves behaviour from evaluative feedback" (2015); the citation matches this one
  confidence 1.00  title ✓  authors ✓  year ✓  journal ✓  id ✗
  Deep learning
  Yann LeCun, Yoshua Bengio, Geoffrey Hinton · 2015 · Nature · journal article
  doi:10.1038/nature14539  openalex:W2919115771  pmid:26017442
```

It works for people at a terminal and for AI agents, which tend to recall
DOIs from memory and get them wrong.

## Install

```sh
brew install transilluminate/tap/aspero
```

<details>
<summary>Other ways: install script, Cargo</summary>

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/transilluminate/aspero/releases/latest/download/aspero-installer.sh | sh
cargo install aspero
```

</details>

It works without setup. Two optional settings help:

| Variable | Why |
|---|---|
| `OPENALEX_API_KEY` | A free [OpenAlex](https://openalex.org) key: enables title searches ($1 a day free; a check costs about $0.001) |
| `ASPERO_MAILTO` | Your email, sent to Crossref's polite pool |

## For people

### Check a citation

```sh
aspero verify "Vaswani A et al. Attention is all you need. NeurIPS 2017. arXiv:1706.03762"
```

```console
VERIFIED  Vaswani A et al. Attention is all you need. NeurIPS 2017. arXiv:1706.03762
  confidence 0.97  title ✓  authors ✓  year ✓  id ✓
  Attention Is All You Need
  Ashish Vaswani, Noam Shazeer, Niki Parmar, et al. · 2017 · neural information processing systems · conference paper
  openalex:W2626778328  arxiv:1706.03762  doi:10.48550/arxiv.1706.03762
```

Each citation gets one of four verdicts:

| Verdict | Meaning |
|---|---|
| **verified** | The work exists and the details match |
| **plausible** | Looks like this work, but something differs: check it |
| **mismatch** | The DOI or arXiv ID is another work's, or doesn't exist; the right work is named |
| **not found** | No matching work: possibly invented |

### Check a whole reference list

BibTeX, RIS, CSL-JSON, or a Word document's Zotero or Mendeley citations:

```sh
aspero check refs.bib
aspero check paper.docx
```

```console
╭────────┬────────────┬───────────┬──────────────────────────────────────────────────────────────────────╮
│ Status ┆ Key        ┆ Verdict   ┆ Findings                                                             │
╞════════╪════════════╪═══════════╪══════════════════════════════════════════════════════════════════════╡
│ ok     ┆ lecun2015  ┆ verified  ┆                                                                      │
├╌╌╌╌╌╌╌╌┼╌╌╌╌╌╌╌╌╌╌╌╌┼╌╌╌╌╌╌╌╌╌╌╌┼╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌┤
│ info   ┆ jumper2021 ┆ verified  ┆ • add doi = {10.1038/s41586-021-03819-2}                             │
│        ┆            ┆           ┆ • year 2020 → 2021 (often preprint vs published, or online vs print) │
├╌╌╌╌╌╌╌╌┼╌╌╌╌╌╌╌╌╌╌╌╌┼╌╌╌╌╌╌╌╌╌╌╌┼╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌┤
│ ERROR  ┆ made2019   ┆ not found ┆ no matching work found                                               │
╰────────┴────────────┴───────────┴──────────────────────────────────────────────────────────────────────╯
refs.bib: 3 entries, 2 verified; 1 with errors, 1 with suggestions
```

### Look things up and cite them

```sh
aspero lookup 10.1038/nature14539 arXiv:1706.03762    # DOIs, arXiv, PMIDs, ISBNs, article URLs
aspero lookup --style apa 10.1038/nature14539         # a formatted reference (`aspero styles` lists them)
aspero lookup --format bibtex 10.1038/nature14539     # or ris, csl-json
aspero search "sepsis fluid resuscitation" --year 2020..
```

```console
LeCun, Y., Bengio, Y., & Hinton, G. E. (2015). Deep learning. Nature, 521(7553), 436–444. https://doi.org/10.1038/nature14539
```

Every command's `--help` has examples. The [command guide](docs/cli.md)
covers the rest:
- whole bibliographies in a citation style;
- publishers' web pages;
- which paper a PDF is;
- the identifiers in your notes;
- a paper's references, and what a set of papers is missing.

### A verdict looks wrong?

`aspero verify --report "<citation>"` prints a link to a pre-filled
[wrong-verdict issue](https://github.com/transilluminate/aspero/issues/new?template=wrong-verdict.yml).
Nothing is sent unless you open it and submit. Anything else that looks
wrong is welcome as a [bug report](https://github.com/transilluminate/aspero/issues/new?template=bug.yml).
How accuracy is measured: [docs/accuracy.md](docs/accuracy.md).

## For agents

### As MCP tools

```sh
claude mcp add aspero -- aspero mcp
```

`aspero mcp` serves these tools over stdio. Results are the JSON the CLI
prints, with a short text summary.

| Tool | Does |
|---|---|
| `verify` | Check one citation (text or fields) or a batch |
| `lookup` | Works by identifier: DOI, arXiv, PMID, PMCID, ISBN, URL |
| `search` | Find works: keywords, or a query tree (author, title, year, cites, not retracted, …) |
| `search_supports` | Whether a source can run a query tree, and if not why (offline, free) |
| `identify` | Which work a document is, from its first page's text |
| `references` | The works a work cites |
| `citing_works` | The works that cite a work |
| `analyse` | A set of works: retracted references, odd ones out, works probably missing, related works |

Results are lean by default (a search hit names its first three authors);
pass `full: true` for every field. Each session may spend up to
`--budget` dollars (default $0.25) on OpenAlex searches, and every result
reports its spend.

### From the shell

When output is piped, it's JSON, one object per result (`--format jsonl`
streams them as they finish). Batch input is one claim per line on stdin:
text, or JSON fields, which are more reliable.

```sh
aspero verify - < citations.txt
echo '{"title": "Deep learning", "authors": ["LeCun Y"], "year": 2015, "doi": "10.1038/nature14539"}' | aspero verify -
aspero check --fail-on warning --format json thesis.ris
```

Act on the exit code:

| Code | Meaning |
|---|---|
| 0 | Success (`verify`: every citation verified) |
| 1 | Internal error |
| 2 | Invalid usage or input |
| 3 | A work wasn't found |
| 4 | A source was unavailable: retry later |
| 5 | Throttled, or the day's OpenAlex budget is spent |
| 6 | Credentials rejected |
| 7 | Unsupported by the enabled sources |
| 8 | Unexpected response from a source |
| 9 | A citation doesn't check out (`verify`: mismatch or plausible; `check`: an entry reached `--fail-on`) |

aspero is polite and cheap by design. It asks free sources first and paces
each one. It caches answers: records for a week, searches and "not found"
for a day. `--fresh` re-checks past the cache before you submit.

## More

- [Command guide](docs/cli.md): every command, the output formats,
  settings, caching and the OpenAlex budget
- [Accuracy](docs/accuracy.md): how verdicts are measured, and the results
- [Embedding aspero](docs/embedding.md): the Rust crates, the Swift
  bindings, and the MCP server an app can host
- [DESIGN.md](DESIGN.md): architecture, scoring rules and provider notes
- Development: `just check` runs what CI runs; `just` lists the rest

## Licence

MIT OR Apache-2.0, at your option. The bundled citation styles are from
the Citation Style Language project, under CC BY-SA 3.0 (`aspero styles
--credits`). Third-party crates keep their own licences: `aspero licences`
lists them, and `--full` prints their notices.
