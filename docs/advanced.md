# Advanced guide

Every command's `--help` has examples and the exit codes, and `aspero`
alone prints an overview. This guide groups the commands by task. Every
`aspero …` line in it is checked against the CLI in CI
(`crates/cli/tests/docs.rs`), so a renamed flag fails the build rather
than this page. Scripts and agents: see [llm.md](llm.md) for the JSON and
the codes.

## Install

```sh
brew install transilluminate/tap/aspero        # macOS, Linux
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/transilluminate/aspero/releases/latest/download/aspero-installer.sh | sh
cargo install aspero                           # from source
```

It needs no setup. Two optional settings help:

| Variable | Why |
|---|---|
| `OPENALEX_API_KEY` | A free [OpenAlex key](https://openalex.org/settings/api-key): enables title searches ($1 a day free; a check costs about $0.001) |
| `ASPERO_MAILTO` | Your email, sent to Crossref's polite pool |

## Check citations

```sh
# One citation, as text or as fields
aspero verify "Vaswani 2017 Attention is all you need"
aspero verify --title "Deep learning" --author LeCun --year 2015 --id 10.1038/nature14539

# Many: one claim per line on stdin, text or JSON fields
aspero verify - < citations.txt
pbpaste | aspero verify --split -      # a pasted reference list, numbered or wrapped

# A whole bibliography: BibTeX, RIS, CSL-JSON, or a Word document's
# Zotero/Mendeley citations (CI-friendly: exits 9 on errors)
aspero check refs.bib
aspero check paper.docx
aspero check --fail-on warning --format json thesis.ris
```

What `verify` and `check` catch:
- invented papers;
- real DOIs attached to the wrong work;
- nonexistent DOIs, with the right one suggested;
- wrong years and misattributed authors;
- retracted papers;
- duplicates and missing DOIs.

Look-alike re-deposits of famous papers are told apart by year and
authors.

## Look up and cite

```sh
# DOIs, arXiv IDs, PMIDs, PMCIDs, NBK IDs, ISBNs, Elsevier PIIs, and their
# URLs, publishers' article pages included
aspero lookup 10.1038/nature14539 arXiv:1706.03762 "ISBN 978-0-262-03561-3"
aspero verify https://www.sciencedirect.com/science/article/pii/S2772940026000032

# Write what's found as BibTeX, RIS or CSL-JSON, or as a reference list in a style
aspero lookup --format bibtex 10.1038/nature14539 arXiv:1706.03762
aspero verify --format ris - < citations.txt
aspero verify --style vancouver - < citations.txt
aspero styles                              # the bundled styles; --style also takes a .csl file

# A work's full record, abstract and free copy
aspero lookup --full 10.1038/nature14539
aspero resolve --abstract "Jumper J et al. Highly accurate protein structure prediction with AlphaFold. Nature 2021"
```

`open_access.free_copy` says whether a work's free copy is a PDF a
program can fetch (`pdf`), readable only in a browser (`browser_only`:
many publishers' and PubMed Central's PDF links turn scripts away), or
unknown (`none`). `lookup --full` asks PMC's open data on AWS for the PDF
of a free PMC copy that has only a page. `--full` also lists every free
copy known in `open_access.copies`, the best first, each with its host,
page, PDF, licence and version: try the next when one can't be had.

## Web pages and PDFs

```sh
# An article page whose address doesn't say which work it is (JAMA,
# Oxford Academic): its saved markup's citation tags, read offline
aspero verify --html page.html --url https://jamanetwork.com/journals/jama/fullarticle/2856706

# Or its address and the title a browser gave it: the site's publisher
# decides between works of the same title
aspero verify --url https://jamanetwork.com/journals/jama/article-abstract/2856706 \
  --title "Treatment of Acute Ischemic Stroke: A Review | JAMA | JAMA Network"

# A page that isn't a scholarly work (Wikipedia, news, guidance): its
# record, or a web citation of it
aspero verify --html page.html --url https://en.wikipedia.org/wiki/Gene_Hackman --format bibtex

# Which paper is this PDF? From its first page's text. pdftotext comes with
# Poppler: brew install poppler, or apt install poppler-utils
pdftotext -l 1 paper.pdf - | aspero identify --title "Deep learning"
```

## Find identifiers in documents

```sh
aspero scan notes/*.md                                   # offline
aspero scan --format jsonl page.md | aspero lookup -     # then look them up
```

## Search

```sh
aspero search "protein folding" --year 2020.. --source europepmc
aspero search --author lecun --title "deep learning" --sort most-cited
aspero search sepsis --since 2026-11-01                  # only works added since

# A query tree: the same JSON the MCP `search` tool takes
aspero search --query '{"all": [{"cites": "10.1038/nature14539"}, {"title": "survey"}, {"not_retracted": true}]}'
aspero search --query '{"all": [{"id": "10.1038/nature14539"}, {"not_retracted": true}]}'

# A truncated word: ventilation, ventilator, ventilated, …
aspero search '"sedation interruption" ventilat*'
aspero search --query '{"any": [{"title": "ventilat*"}, {"title": "iron lung", "phrase": true}]}'

# Only reviews, or only trials
aspero search --query '{"all": [{"title": "melasma"}, {"study_kind": "randomised_trial"}]}'
```

A `*` ending a word of three letters or more truncates it, outside phrases,
at OpenAlex (not in a journal's name), Europe PMC and DataCite. Open Library
and Crossref can't, and say so rather than search for the stem. There is no
wildcard inside a word: for `wom?n`, give `woman` and `women` in an `any`.
OpenAlex finds a word's plurals and other endings by itself, but not for the
other words of an `any` that holds a truncated one.

`study_kind` is `review`, `systematic_review`, `meta_analysis`, `trial` or
`randomised_trial`; a review of any kind is found by `review`, and a trial
by `trial`. Europe PMC takes all five, from PubMed's indexing (so a paper
of the last few weeks may be missed); OpenAlex takes `review` alone, and
the others don't say. A work's `study_kinds` list them.

## Citation links

```sh
aspero references 10.1038/nature14539 --limit 50         # the works it cites

# A set of works: which cite retracted work, which are linked to none of
# the others, which works most of them cite but the set lacks
aspero analyse refs.bib --estimate          # what it would cost, free
aspero analyse refs.bib --budget 0.01       # fractions of a cent for 50 works
aspero analyse refs.bib --kinds related     # works around the set, ~$0.006
aspero analyse 10.1056/nejmoa010307 10.1056/nejmoa1401602 10.1056/nejmoa1500896
```

A work whose references OpenAlex doesn't have (often a book) is reported
as such, never as unlinked.

## Output

On a terminal, results are tables; a single `verify` is a short report.
Piped, they're JSON. Choose with `--format`:

| Format | What |
|---|---|
| `table` | One row per result |
| `text` | A detailed report per result |
| `json` | All results as one document |
| `jsonl` | One result per line, as each finishes |
| `bibtex`, `ris`, `csl-json` | What was found, for a reference manager (`lookup`, `search`, `verify`) |
| `cite` | A reference list in `--style apa`, `vancouver`, … or a `.csl` file |

`-v` shows each request (and the concurrency) as it happens:

```sh
aspero verify -v "Bishop CM. Pattern Recognition and Machine Learning. 2006"
```

## Caching

Answers are kept: records for 7 days, searches and "not found" for 1 day,
references for 30 days. Re-checking a bibliography is near-instant and
free.

- `--fresh` checks again past the cache (a retraction or correction since,
  a work registered since it was "not found") and caches the new answers.
  Where a source fails, the cached answer is served, marked stale, and the
  source is named among the errors.
- `--no-cache` neither reads nor writes the cache.
- `aspero cache stats`, `aspero cache clear` and `aspero cache path`
  manage it.

## The OpenAlex budget

Lookups are free. OpenAlex title searches cost $0.001 each, and a check
uses at most two. A free key gives $1 a day, which covers hundreds of
checks. `aspero budget` shows what's used today.

OpenAlex gives one key per account, shared with your scripts and other
tools. So aspero counts two things: what's *used* on the key today (by
anything), and what aspero has *spent here* (its own calls through this
cache file). A paid call goes ahead:

1. while the free allowance used today is under `--openalex-cap-usd`;
2. once the allowance is past that cap but not all gone: no, the rest is
   held back for other tools;
3. once the allowance is all gone: on prepaid credit, while the credit
   spent here today is under `--openalex-credit-cap-usd` ($0.25 unless
   set; 0 never spends credit);
4. once that cap is reached: no, until midnight UTC.

A last call, or calls in flight together, can pass a cap by their own
cost, and others' spending shows only in the next response.

## Settings

Each is a global flag, or its environment variable:

| Flag (variable) | Effect |
|---|---|
| (`OPENALEX_API_KEY`) | A free [OpenAlex key](https://openalex.org/settings/api-key): enables title searches |
| (`ASPERO_MAILTO`) | Your contact address, sent to polite API pools (Crossref) |
| (`ASPERO_CACHE_DIR`) | Where to keep the answer cache |
| `--openalex-cap-usd USD` (`ASPERO_OPENALEX_CAP_USD`) | Stop paid calls once today's use reaches this. Lookups go on; checks fall back to the free sources; searches that need OpenAlex fail (exit 5) |
| `--openalex-credit-cap-usd USD` (`ASPERO_OPENALEX_CREDIT_CAP_USD`) | Prepaid credit aspero may spend here today once the free allowance is gone (default 0.25) |
| `--without europepmc,openlibrary` (`ASPERO_DISABLED_SOURCES`) | Sources never to ask: `openalex`, `crossref`, `datacite`, `doi`, `europepmc`, `openlibrary` |
| `--cache-found-days N` (`ASPERO_CACHE_FOUND_DAYS`) | How long a found record is trusted (default 7) |
| `--cache-not-found-days N` (`ASPERO_CACHE_NOT_FOUND_DAYS`) | How long a "not found" is trusted (default 1) |
| `--cache-max-mb N` (`ASPERO_CACHE_MAX_MB`) | Limit the cache's size; the least recently used answers go first |

## Behaviour on the network

- **Polite:** per-source pacing, backoff on rate limits, a contact address
  in the user agent. Lookups fall back source by source rather than asking
  all at once.
- **Hosts:** the six sources' APIs (`api.openalex.org`, `api.crossref.org`,
  `api.datacite.org`, `doi.org` and the agency it redirects a DOI to,
  `www.ebi.ac.uk`, `openlibrary.org`). PMC's open data
  (`pmc-oa-opendata.s3.amazonaws.com`, sent only the PMCID) is asked only
  by `lookup --full` and an embedding app's free-copy call.

## In a browser

The try-it page ([transilluminate.org/aspero](https://transilluminate.org/aspero/)) is `crates/wasm`
(aspero-wasm: `verify`, `lookup` and `search` as WebAssembly) in a
terminal page, `web/try/`, which any static host can serve. The Pages
workflow publishes it from each release's tag.

- **Sources:** the free ones from the browser; OpenAlex only with a key
  the visitor types, and then never prepaid credit. No PMC free copies.
- **Patience:** a person is waiting, so each source gets a few seconds
  and one retry (the engine's interactive patience); one that runs out is
  named in a warning, and the others' answer stands.
- **Cache:** answers are kept in the tab's memory (up to 50 MB, least
  recently used first out) until it's reloaded; `--fresh` asks again and
  `forget` empties it.
- **"What it asked":** every request as it happens, with a clock on any
  still waiting, and aspero's own log (the lines `-v` prints).

To build and serve it locally: `rustup target add wasm32-unknown-unknown`,
then `just wasm` (it names the `wasm-bindgen-cli` version to install, and
runs Binaryen's `wasm-opt -O1` if present) and `just try [port]`.
Embedders get `setLog`, `clearCache` and `cacheSize` besides the three
commands; see the crate's docs.

## Licences

```sh
aspero licences          # the crates and data aspero is built from
aspero licences --full   # the third-party notices
aspero styles --credits  # the citation styles' authors and licence
```
