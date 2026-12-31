# aspero for agents and scripts

Dense reference for a model or a script calling aspero. It covers only
what `aspero <command> --help` doesn't: what to do with a verdict, the
result's JSON, the reason codes, exit codes and costs. The tables here are
checked against the code in CI (`crates/cli/tests/docs.rs`).

## Setup

- MCP over stdio: `claude mcp add aspero -- aspero mcp`, or any client
  that launches `aspero mcp`.
- Shell: piped output is JSON. `--format jsonl` gives one result per line
  as each finishes, in any order. Match them up by `claim_key` (echoed
  from your input's `key`) or `input`.
- Batch input: one claim per line on stdin (`aspero verify -`). Each line
  is free text, or a JSON object: `{"key", "text", "title", "authors",
  "year", "journal", "volume", "page", "doi", "arxiv", "id", "ids",
  "site"}`. Unknown keys are refused.
- A reference you have as written: pass it whole as `text`. aspero reads
  layouts better than a split into fields. Use fields only when you hold
  structured data.

## What to do with a verdict

| `verdict` | Do |
|---|---|
| `verified` | Cite `best_match.work`. Prefer its `canonical_id` and `url` over what you had |
| `plausible` | Don't cite as-is. Read `reason.differs`; fix those fields from `best_match.work`, or ask the user |
| `mismatch` | The identifier is wrong. If `best_match` exists, it's the work the citation describes: use its ids. Otherwise drop the citation |
| `not_found` | Treat as unsupported, possibly invented. Don't fill in a DOI from memory |
| `unverifiable` | Sources failed: retry later (exit 4 or 5). Not evidence either way |
| `invalid` | The claim couldn't be read (`reason_text` says why). Fix the input |

A wrong year is a strong signal: famous papers have look-alike
re-deposits with the same title and authors.

## Result shape (verify)

```text
verdict           verified | plausible | mismatch | not_found | unverifiable | invalid
reason.code       see "Reason codes"
reason.differs[]  {field, cited, actual}: field is title, authors, year, journal,
                  volume, first_page, kind, identifier, …
reason_text       one sentence for a human
input, claim_key  echoed; claim = the claim as understood; read = fields read from text
best_match        absent when nothing matched
  .confidence     0..1
  .checks         {title, authors, year, container, volume, page, ids}:
                  match | partial | mismatch | unknown (unknown = nothing to compare);
                  page is partial when the first page agrees and the last page
                  differs ("436-50" for 436-444); the verdict doesn't depend on it
  .found_by[]     {provider, via, rank}
  .work           canonical_id, ids[], title, authors[{name, orcid?, openalex_id?}],
                  issued (YYYY[-MM[-DD]]), issued_print?, container, type (CSL),
                  study_kinds[]?,
                  url, cited_by_count, open_access, notices[], notice_for?
errors[], error_kinds[]   sources that failed (searching, looking up, asked for notices;
                          asked again past the cache, an old answer standing in)
                          but didn't stop the verdict: notices may be incomplete
```

- **Identifiers** are `kind:value`: `doi:10.1038/nature14539` (lower
  case), `pmid:…`, `pmcid:…`, `arxiv:…`, `isbn:…`, `openalex:W…`. The
  `canonical_id` is the one to store.
- **`open_access.free_copy`:** `pdf` means `pdf_url` is fetchable by a
  program. `browser_only` means free to read but scripts are turned away:
  give the user `url`. `none` means no free copy is known. With `full`,
  `open_access.copies` lists every free copy known, the best first: try
  the next when one can't be had.
- **`notices[]`:** retractions, corrections and expressions of concern,
  each with its own id. A retracted work can still be `verified` (it
  exists), so always check `notices`. With `errors`, an empty
  `notices` isn't "none": a source that lists them failed.
- **`study_kinds[]`:** `review`, `systematic_review`, `meta_analysis`,
  `trial` and `randomised_trial`, the broader kinds beside the particular.
  Absent means no source said, not that it's neither: most come from
  PubMed's indexers, weeks after a paper is out.
- **Lean results:** add `--full` (CLI) or `full: true` (MCP) for every
  field, and `--abstract` (CLI) for abstracts where a source has one.

## Reason codes

| `reason.code` | Verdict | Means |
|---|---|---|
| `matches` | verified | The citation matches the work |
| `id_exists` | verified | The identifiers exist; nothing else was given to compare |
| `id_agrees` | verified | The identifiers exist and the citation agrees |
| `partly_matches` | plausible | Partly matches; `differs` lists what |
| `id_partly_matches` | plausible | The identifiers exist and the citation partly matches; or one of several is wrong or doesn't exist, and `differs` has it |
| `unconfirmed` | plausible | Nothing differs, but too little to confirm (no authors, id or journal and place) |
| `closest` | mismatch | The closest work shares the title, but other details differ |
| `id_elsewhere` | mismatch | The identifiers are another work's; the citation matches `best_match` |
| `id_disagrees` | mismatch | The identifiers' work doesn't match the citation, and no other does |
| `id_missing_elsewhere` | mismatch | The identifiers don't exist; the citation matches `best_match` |
| `no_match` | not_found | No matching work |
| `id_missing` | not_found | The identifiers don't exist, and nothing matches |
| `providers_failed` | unverifiable | Sources failed; nothing conclusive |
| `internal_error` | unverifiable | aspero failed on this claim (a bug: please report); the batch went on |
| `invalid_claim` | invalid | The claim couldn't be read (embedders' stored reasons; the CLI gives `verdict: invalid`) |

## MCP tools

| Tool | Use it to |
|---|---|
| `verify` | Check citations (text or fields; one or a batch). The main tool |
| `lookup` | Resolve identifiers or article URLs to full records; `full` adds notices, open access and the abstract from any source (`abstract_source`) |
| `search` | Find works by keywords or a query tree (`all`/`any`/`none` of keywords, title, author, journal, abstract, years, type, `study_kind`, `cites`, `not_retracted`, …). `ventilat*` finds every word so begun |
| `search_supports` | Check a query tree against a source before searching (offline, free) |
| `identify` | Work out which work a document is, from its first page's text |
| `references` | List the works a work cites |
| `citing_works` | List the works that cite a work |
| `analyse` | Audit a reference list: retracted references, odd ones out, probably missing works, related works. Call with `estimate_only` first |

Results are the CLI's JSON as structured content, plus a one-line text
summary. Every result reports `usage` and the session's spend.

## Costs and limits

- Lookups by identifier are free. OpenAlex title searches cost $0.001
  each, and a `verify` makes at most two, only when identifiers and free
  sources didn't settle it.
- The MCP server caps each session at `aspero mcp --budget` dollars
  (default $0.25). Past it, tools that may spend are refused; free ones
  go on.
- The CLI caps today's OpenAlex spend: see the
  [advanced guide](advanced.md#the-openalex-budget). `aspero budget`
  shows what's left.
- Answers are cached (records 7 days, not-found 1 day), so re-checking is
  free. Pass `--fresh` (CLI) before relying on a check for submission.

## Exit codes

| Code | Meaning | Do |
|---|---|---|
| 0 | Success (`verify`: all verified) | Continue |
| 1 | Internal error | Report it |
| 2 | Invalid usage or input | Fix the command |
| 3 | A work wasn't found | See `not_found` |
| 4 | A source was unavailable | Retry later |
| 5 | Throttled or out of budget | Wait, or raise the cap |
| 6 | Credentials rejected | Check `OPENALEX_API_KEY` |
| 7 | Unsupported by the enabled sources | Use another source (`--source`) or drop `--without` |
| 8 | Unexpected response from a source | Retry; report if it persists |
| 9 | A citation doesn't check out | Read each result's verdict |

With several results, the exit code is the most actionable one, in this
order: usage, then credentials, then throttled, then unavailable,
unexpected or internal, then unsupported, then a citation that doesn't
check out, then not found.
