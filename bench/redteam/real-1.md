# real-1: reference lists from published papers

`real-1.jsonl` holds 486 reference-list entries from 85 openly licensed
papers (journal articles, preprints and repository deposits), as a PDF
reader read them from the published PDFs. Each was judged against free
bibliographic sources. Unlike the red-team corpora, this is **typical
input**: what a reader pastes or extracts from a real paper, including
the paper's own citation slips and the reader's mistakes.

## Provenance and licence

- **Text.** Each `claim` is one entry exactly as the PDF reader returned
  it. **It is machine-read and may hold reading errors** (a line break
  read as a space, an accent set beside its letter, two entries run
  together). We have not corrected the text. We added the labels and
  notes (`category`, `real`, `expect`, `why`).
- **Credit.** Every line names its source paper: `source_credit`,
  `source_doi` (empty for a paper without one; its credit then gives an
  arXiv id or the citation) and `source_licence`, an SPDX id.
- **Licences.** Only papers under CC-BY-4.0 (383 entries), CC0-1.0 (96)
  or CC-BY-2.0 (7) are included. Left out:
  - papers whose CC BY licence states no version;
  - CC BY-SA papers;
  - lines that are not references (affiliations, contact details, body
    text).

## How it was drawn and judged

- **Sample.** Up to seven entries per paper were drawn at random (seed
  20261129) from a local set of 184 papers: 1,272 entries.
  - This file is the part of that sample whose papers' licences allow
    redistribution.
  - The other entries stay local. They are scored the same way, and the
    numbers below give both.
- **Judging.** aspero 0.44.7 and 0.45.0 ran every entry live.
  - Two judges, working independently and without aspero or OpenAlex,
    checked every entry that didn't verify, plus a random 120 that did.
  - 116 of those 120 were correct citations of the work aspero named.
  - Verified entries outside the judged sample are labelled
    `r:correct-assumed`.

## Labels

| `category` | Meaning | `real` |
|---|---|---|
| `r:correct`, `r:correct-assumed` | a correct citation of a findable work | true |
| `r:real-error` | the paper's reference itself is wrong in a field (a dropped editor, a missing journal, a wrong year) | false |
| `r:reader-split`, `r:reader-merged`, `r:reader-garbled` | the reader cut an entry short, ran two together, or garbled it | false |

Entries judged not scholarly (software, web pages, reports) or unfindable
in free sources are not in this file.

## aspero's results

Replayed from the live recording. Three entries on 0.45.1 need searches
that hadn't been recorded yet; they count as unverifiable until the next
live run.

```
real-1.jsonl (this file)                   0.45.0             0.45.1
real -> verified                     371/438 (84.7%)    398/438 (90.9%)    >= 85%
real -> verified or plausible        426/438 (97.3%)    429/438 (97.9%)    >= 95%
real -> mismatch or not_found         12/438 (2.7%)       6/438 (1.4%)     <= 3%
wrong -> verified                       2/48 (4.2%)        3/48 (6.3%)     <= 2%
```

`wrong -> verified` is an undercount: verified entries outside the judged
120 are labelled correct, though some will have slips too.

On the full local sample (1,017 correct entries), 0.45.1 verifies 91.2%
(84.3% on 0.45.0), accepts 98.5% (96.5%) and calls 1.2% a mismatch or
not found (3.5%).

- **Tuning.** 0.45.1's fixes were tuned on this sample, so these are
  not held-out figures. A second sample from the same papers, with no
  entry in common, is held out to measure them: real-2 (see the bench
  README), on which 0.45.1 verifies 88.5% of correct entries.
- **Wrong entries.** The "wrong" entries here are real references with
  one slip, not near-misses of other works. The three that verify on
  0.45.1 each name the right work:
  - #37: a page's running head was read into the title;
  - #319: a second editor was dropped;
  - #678: the journal's name is missing.

The fixes these entries prompted, in 0.45.1:
- DOIs a line break split;
- references with no title (physics, chemistry, GB/T 7714);
- words broken at a line's end and accents set beside their letters;
- two-part family names and group bylines;
- other papers of a series, other RFCs, dataset records and books no
  longer taken for the work cited.

No entry or API response in this round contained instruction-like text.
