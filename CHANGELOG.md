# Changelog

Releases 0.10 to 0.19 are in [docs/changelog/0.1x.md](docs/changelog/0.1x.md),
and 0.1 to 0.9 in [docs/changelog/0.0x.md](docs/changelog/0.0x.md).

## 0.60.2

Fixed:

- The HTTP MCP server now stops a cancelled call while it waits for
  the key's or session's budget. It could still send a request and
  incur a charge. Calls already sent still count towards both budgets.
  Closing the connection alone doesn't cancel a call.
- Over HTTP, `analyse` keeps the daily balance it checked before
  starting. A second, failed read could let it spend more than the
  key had left. A low balance no longer hides an invalid `budget`.

## 0.60.1

Fixed:

- Analysing publisher item identifiers (PIIs) respects the budget when
  following their DOIs. An estimate or a run with a zero budget could
  make a paid OpenAlex request.
- If a retraction check falls back to an old page, it keeps the findings
  and reports the check as incomplete, even when the page was empty.
- References and citation searches report an OpenAlex failure when
  another source found the work but couldn't supply its OpenAlex id.
  A timeout could look like a missing work.
- Searches with truncated words bypass pages cached before truncation
  worked. Other searches and cached records remain available.
- `aspero search` warns on stderr when a source ignored a filter, now
  also for JSON Lines and bibliography exports. JSON still lists the
  ignored filters in the result.
- The macOS framework no longer points to temporary object files that
  were deleted during packaging. Those references caused warnings when
  `dsymutil` generated an app's debug symbols.

## 0.60.0

Changed:

- A `*` ending a word of three letters or more in a search truncates it:
  `ventilat*` finds ventilation, ventilator and the rest, at OpenAlex,
  Europe PMC and DataCite. It was searched for as the bare stem, which is
  hardly ever a word, and found next to nothing without saying so (#348).
  In keywords, a title, an author or a container it does as in a query
  tree. Open Library, Crossref and, for a journal's name, OpenAlex refuse
  one with the reason, as all do inside a phrase.
- A wildcard inside a word (`wom?n`, `randomi*ed`) is an invalid query,
  whose message says to give each spelling. It was dropped or escaped.
- **Swift:** `SearchRefusalReason` gains `truncation(field:inPhrase:)` and,
  for a wildcard inside a word, `wildcardInside(field:word:)`, which
  `searchSupports` gives and the search's `badRequest` carries as its
  `refusal` (#349). Rust: `RefusalReason::Truncation` and
  `WildcardInside`, `Capabilities::search_truncation` and
  `aspero_core::truncation`; `QueryNode::validate` and
  `EngineError::InvalidQuery` give a `Refusal`, not a `String`.

Fixed:

- Checking a citation, OpenAlex refused to search for a title holding a
  footnote's star ("Effects of sedation*") or a letter lost to a bad
  encoding ("Na?ve T cells"), or of one word with a question mark
  ("Sepsis?"): it took the mark for a wildcard. It's asked for the words.

## 0.59.0

Changed:

- **Swift:** `VerifyListener.onNotices(index:work:errors:)` gives the best
  match again, whole, in place of its `notices`, `ids` and `openAccess`:
  put it where the result's was, `json` and all (#342). Rust:
  `LateNotices::work`, in place of the same three.
- **Swift:** `McpHost` gains `sessionLimit(event:)`, below: an app's host
  must have it.
- A key with as many MCP sessions open as it may has its longest idle one
  ended for a new one, if that's been idle for 30 s with no request in
  flight (one that has called no tool before any that has). The new one was
  refused whenever the key was at its limit, and a client that went away
  without closing its session held a place for five minutes (#341).

Added:

- Swift: `McpServerConfig.maxSessionsPerKey`, 16 unless given. Rust:
  `HttpConfig::max_sessions_per_key` and `session_min_idle` (#341).
- Swift: `McpHost.sessionLimit(event:)` says when a key's session was ended
  for another, or a new one refused. Rust: `Host::session_limit` (#341).
- Swift: `OpenAccessLookup.asked` lists the sources asked about the work,
  so an app can say "none known" and by whom (#342). Rust:
  `WorkOpenAccess::asked`.

## 0.58.1

Fixed:

- Checking several claims, one slow request for a best match's notices lost
  those of up to ten claims at the 10 s limit, corrections and retractions
  that had arrived among them. Each claim now keeps what arrived, and its
  `errors` name only the sources still out for it (#342).
- Those requests take less time: Crossref and Europe PMC are asked at once,
  and Crossref about three works at a time rather than one.

## 0.58.0

Added:

- Swift: `openAccess(works:)` finds where works in hand can be read free,
  in one batch: OpenAlex and Europe PMC are asked at once, and each work
  gets the best free copy, every other in `copies`, and the PMID and
  PMCID it lacked. With no free copy, `errors` names the sources that
  didn't answer, so worth asking again; with none there, nobody knows of
  one (#340).
- A verified work whose source says nothing of open access (Crossref) has
  Europe PMC's, and its PMID and PMCID, so `free_copy` can look in PMC's
  open data. Its record was read for notices, and the rest dropped. A
  full lookup gains the PMID and PMCID too (#340).
- Swift: `OpenAccess.source` says who said so.
- Rust: `Engine::open_access`; `LateNotices::ids` and `open_access`.

Changed:

- Swift: `VerifyListener.onNotices` also gives the best match's `ids` and
  `openAccess`, to replace its own.
- A full lookup asks OpenAlex and Europe PMC for open access at once and
  gives both's copies, not only the first's to answer.

Fixed:

- OpenAlex's free lookups go on once its daily allowance is spent, one
  work at a time, as they do past a daily cap: a refused search stopped
  them too until the reset. If OpenAlex refuses one of those for the
  allowance as well, everything waits for the reset, as before (#340).
- OpenAlex asking to slow down once the allowance is spent isn't taken
  for a spent allowance.
- PubMed's record of an author manuscript may give the DOI's ending for a
  page: no longer taken for a different page from the registry's, which
  left out its notices, PMID and PMCID, and was shown as a disagreement.
- An article Europe PMC gives as closed under a Creative Commons licence
  has no open access said, rather than "closed" (#340).

## 0.57.1

Fixed:

- Finding abstracts at other sources is quicker: Europe PMC, OpenAlex and
  Crossref are asked at once, not one after another, and DataCite and
  doi.org only about works Crossref hasn't. They came before Europe PMC,
  doi.org one DOI at a time, and had only Crossref's record again.
- Rust: `Capabilities::registers_dois`.

## 0.57.0

Added:

- A work's abstract from another source where its own has none, over the
  FFI and MCP: OpenAlex and Crossref lack many that Europe PMC has. A
  lookup with `full` fills it in, and Swift's `abstracts(works:)` does for
  works in hand, such as a search's results, in one batch.
  `Work.abstractSource` (`abstract_source` in the JSON) says whose it is.
  With no abstract, `errors` names the sources that didn't answer, so
  worth asking again; with none there, nobody has one (#337).
- Rust: `AbstractsReport::errors`, a list per work, and
  `Work::abstract_source`.

Fixed:

- A free copy listed under a repository's name (RePEc, LA Referencia, a
  university's archive) but only a link to the publisher's own site is
  the publisher's copy: named so, listed once, and its PDF given to the
  publisher's entry when that has none. So more best copies have a PDF
  (#336).
- A repository's own PDF whose page is only the DOI's link is no longer
  joined with the publisher's page under the repository's name.

## 0.56.0

Added:

- Every free copy known of a work, not only the best one, to try when
  that can't be had: `open_access.copies`, the best first, each with its
  host's name, whether that's the publisher's site or a repository, its
  page, PDF, licence, version, who said so, and its own `free_copy` kind.
  They're from OpenAlex, Europe PMC and PMC, from a search or a lookup,
  and take no further request. Each is listed once, never another
  version's, and 20 at most. In the JSON with `--full`; Swift:
  `OpenAccess.copies`, of `OpenAccessCopy`. A work already in the cache
  has none until it's fetched again (#334).

## 0.55.0

Added:

- Why a source can't run a search comes as data beside the English, to
  word or act on: can't search by a field, filter by something, tell a
  kind of study, follow a relation, combine these with any, leave them
  out, require two at once, search for phrases, find works by a kind of
  identifier, or by date added (and whether a paid plan would), or sort
  so. Swift: `searchSupports` gives a `SearchRefusal` (the source, the
  `reason`, the English `message`, and `noOtherSource`), and a failed
  search's `Failure.refusal` the same (#330).

Changed:

- Swift: `searchSupports` returned the English alone; it's now
  `searchSupports(…)?.message`. `Failure` has `refusal`.
- Rust: `Provider::express` and `since_unsupported` give a `Refusal`, as
  `Error::UnsupportedQuery` holds. `Engine::search_refusal` is
  `search_supports_since` with it.
- A search by a field or in an order the source lacks says so in a
  sentence: "datacite can't sort newest first", for "sorting newest
  first".

## 0.54.1

Fixed:

- Crossref refused much of a long reference list ("rate limited") while
  its searches were slow, and a reference could come back `unverifiable`
  for it. It limits requests in flight, counting its searches and its
  single-work lookups together, and 0.52.1 had begun sending more of the
  lookups beside the searches. Each refusal now lowers how many requests
  aspero has in flight there and holds the next back a moment; answers
  raise it again. Live, on 120 references from published papers, refusals
  fell from 130 to 30 and references left unchecked by a rate limit from 2
  to none.

## 0.54.0

Added:

- Searches narrowed to reviews or to trials: `study_kind` in a query tree,
  as `review`, `systematic_review`, `meta_analysis`, `trial` or
  `randomised_trial` (Swift: `SearchFilterValue.studyKind(kind:)`, and
  `studyKind` in a source's filters). Europe PMC takes all five, OpenAlex
  `review` alone, saying why for the rest (#326).
- Works say which they are: `study_kinds` in the JSON (`Work.studyKinds`),
  each kind with the broader one, from Europe PMC's publication types and
  OpenAlex's. None means no source said so. Records cached before this
  have none until fetched again.

Changed:

- Rust: `FilterValue` and `Filter` have `StudyKind`, and `Work` has
  `study_kinds`. Swift: `Work` has `studyKinds`, and `SearchFilter` and
  `SearchFilterValue` a case each.

## 0.53.5

Fixed:

- The macOS static library exported all it's built from, its SQLite
  included, and an app using SQLite itself was given that one, all but the
  few functions it lacks, with nothing to say so. It exports UniFFI's
  functions now, and AWS-LC's versioned names: an app gets the system's
  SQLite, and must link it if it relied on this one. The download is
  16 MB, from 26 (#323).
- The bundled SQLite counted its memory in use, taking one lock for every
  allocation. It's built without (`LIBSQLITE3_FLAGS`), except by `cargo
  install`, or a crate that depends on aspero's.

## 0.53.4

Fixed:

- A correction titled just as the article it corrects was taken for the
  article where an index has it as one, though the registry says what it
  corrects. Cited by its own volume and page, it's still what is meant.
- RIS files with lines before the first record ("Provider: …"), and any
  bibliography starting with a byte-order mark, as some Windows programs
  write, weren't recognised.
- Of ISBNs a field holds apart by spaces, as Zotero writes them, or with a
  remark after ("(hardcover)"), none was read.
- An identifier with its own label in a field for its kind (`doi:10.…` in
  a claim's `doi`, `arXiv:…` in a citation template's `arxiv`) was refused
  or passed over. A bad one is quoted as written.
- A title such as "Whole-body CT - when and why" was cut short at its
  capitals in a RIS record pasted on one line.
- In Word documents, letters written by number (`&#233;`) were dropped.
- Finding identifiers in one long line, as in a minified file, took time
  in the square of their number: 40,000 took minutes.
- MCP over HTTP: an analysis ran within what its session had left, not its
  key. It could pass the key's daily budget by a cent or two.
- `aspero resolve --format jsonl` didn't say which claim a candidate was
  for, and left out claims it couldn't read and sources that failed.
  Each line has `input`, `claim` and `claim_key` now, as `verify`'s do.

## 0.53.3

Fixed:

- Checked again past the cache (`Patience.fresh`, `--fresh`) with a source
  down, a claim was given that source's old answer, notices too, with
  nothing to say so. The source is in `errors` now, beside the answer; the
  verdict doesn't weigh it. A cache-only call still names none.
- OpenAlex's spent budget was waited out by a clock that stops while a Mac
  sleeps: closed overnight, it went unasked for hours after the budget was
  back. And a reset just passed was waited out an hour.
- A request given up on while it waited its turn kept its place, so the
  next waited behind it: after a run of quickly verified claims, Open
  Library was hardly asked. A turn is taken only when it comes. Store:
  `Pacing::claim_due`.
- Time run out waiting behind other requests counted against the source,
  and five in a row shut it out for five minutes. It counts only once the
  source has had five seconds to answer.
- A 403 from Crossref or DataCite, which take no key, was taken for a
  rejected one, and shut them out until aspero was restarted; so was one
  from a network that blocks OpenAlex. They're failures of the source,
  not insisted on. A 401 or 403 from any source is no longer retried.
- Looked up with others, a DOI OpenAlex hasn't was given the record of
  another DOI's twin, if there was just one over. It's asked alone.
- A DOI whose page is gone (doi.org redirects, and there's a 404 there)
  was said not to exist. Core: `HttpResponse::redirected_to`.
- A caller waiting for a lookup another had begun waited as long as that
  one would, not as long as its own patience.
- Where a claim's progress is followed, its verdict so far could wait up
  to its deadline on the search it was made during.
- Making room in a cache with a size limit read every identifier it had,
  for each record dropped: seconds, or minutes for a large one.

## 0.53.2

Fixed:

- A DOI, PMID or arXiv identifier that doesn't exist, beside another
  that is the work's, was passed over: the citation was verified, and both
  said to exist. It's plausible now, for `id_partly_matches`, with the
  identifier among what differs and the work's own of that kind, if it
  has one; `reason_text` says the paper is found and which identifier
  doesn't exist.
- An identifier was said not to exist when one source hadn't it and the
  one that might have failed (doi.org timing out): `not_found`. It's
  `unverifiable`, and a lookup's status `failed`, unless a source whose
  "no" is final said so: doi.org of a DOI or arXiv identifier, Europe PMC
  of a PMID. `LookupResult::errors` names the failures that leave it open.
- A bioRxiv or medRxiv page's address, as a browser shows it
  (`…/10.1101/2020.01.01.123456v1`), was read as a DOI ending `v1`, which
  doesn't exist: a right citation was a mismatch, its address alone not
  found. The version, and what follows it, is left off on those hosts.
- A DOI in an address's query (`?id=10.1371/…&type=printable`) ran on
  into the next value, and one encoded there (`10.1371%2F…`) wasn't read.
- Titles from a `.bib`, RIS or CSL-JSON file, or a pasted BibTeX entry,
  kept LaTeX's or HTML's formatting (`\textit{Escherichia coli}`,
  `H$_2$O`), whose names counted as words of the title: a right one was
  plausible at most. Core: `publication::unformatted`.
- A title with one word begun the other way ("hypokalaemia" for
  "hyperkalaemia", "ineffective" for "effective") counted as misspelt,
  and was verified. It's plausible, the title to check.
- A right DOI ending its line, with another paper's PMID after it, was
  verified; on one line it was plausible, as it is now either way.
- A reference list under a numbered heading ("5. References") was read as
  one reference, and a plain heading right over an unnumbered list joined
  its first. One whose numbers skip or begin again (a second chapter's)
  had the rest joined to the last.
- A journal's abbreviation that could be spelt from another's letters
  ("Nat Med" for Nature Methods, "J Appl Phys" for the Journal of Applied
  Physiology), and one-word names a plural apart ("Cancer", "Cancers"),
  counted as the same journal. A paper cited in the other is plausible.
- PubMed's supplements ("2017;31 Suppl 1:S71-S77") were read as volume 1,
  so a right reference was plausible at most; and a title's "Genesis
  1:26-28" as the volume and page, where the reference gives them after.
- A pasted BibLaTeX entry's `journaltitle` wasn't read, so a wrong one
  went unsaid.
- `aspero resolve` could panic, and a verification end `internal_error`,
  when a third source answered after a record had joined two candidates.
- `Verification::read` gave the title and authors less well than its
  documentation says: without the best match to tell them by.
- A verification's usage left out the OpenAlex searches it stopped
  waiting for once the claim was verified: charged all the same, and
  29% of the OpenAlex requests of one long run. An MCP key's daily
  budget, a session's, and totals an app keeps from `verify` ran behind
  what was spent. They're counted now, at OpenAlex's list price; the
  spending caps always had them. Core: `Provider::search_cost`.

## 0.53.1

Fixed:

- A `.bib` entry whose `crossref` or `xdata` led back to itself, a
  `@string` defined by itself, or a long enough chain of either
  overflowed the stack, which ended the process. An entry's looping link
  is now left out and the entry read; a looping `@string` that an entry
  uses is an error naming its line, as are chains of more than 32, braces
  more than 64 deep (thousands also took seconds to read), and strings or
  links that expand to more than 128 MiB.
- FFI: the last hold on an `Aspero` let go by one of its own calls (an
  agent's, still running when the app replaced its handle) ended the app.
  A handle now lets go of its runtime without waiting, so dropping one
  no longer holds the app's thread for a name lookup still out, either.
- `claim_from_page`: a page whose title or tags held a great many `&` or
  `<` could take minutes.

## 0.53.0

Added:

- MCP over HTTP: an app's own prompts (#317), workflows a client shows
  as commands. `Host::prompts()` (default none) lists them, each with a
  title, description, string arguments and a scope like a tool's; a key
  lists and gets only those whose scope it holds. `Host::prompt(name,
  arguments, caller)` answers a `prompts/get`, after the server has
  checked the name, the scope and the arguments (required ones given,
  no unknown ones, all strings), within the host timeout and 64 KiB of
  text (`MAX_PROMPT_BYTES`): past it an error, never a cut. `prompts` is
  declared only while the host has some; `HttpServer::host_prompts_changed()`
  and a key's scope change send `notifications/prompts/list_changed`. A
  prompt's name is unique among the host's (`StartError::PromptNameClash`);
  prompts and tools may share a name. FFI: `HostPrompt`,
  `HostPromptArgument`, `HostPromptMessage`, `HostPromptRole`;
  `McpHost.prompts()` and `McpHost.prompt(name:arguments:caller:)`, new
  requirements of the protocol (return `[]` and throw `notFound` to
  serve none); `McpServer.hostPromptsChanged()`;
  `McpError.promptNameClash`.

## 0.52.1

Changed:

- Crossref's single-work lookups (`/works/{doi}`) are paced on slots of
  their own, 5 a second, beside its lists' (searches, batched lookups)
  3: Crossref allows single works faster. The notices a verify or a
  full lookup asks of it for 10 works or fewer go one by one, so they
  no longer wait behind, or slow, the searches; a batch's notices are
  asked in chunks of at most 10.

## 0.52.0

Changed:

- `verify` asks for the verdict's work's notices as `lookup --full`
  does: the DOI's registry's and Europe PMC's, in both directions,
  dated. A retraction or expression of concern only Europe PMC lists is
  now in `notices`. For the best match only, cached like lookups; a
  batch asks in chunks of 10 claims as they're verified, beside the
  rest, and waits at most 10 s for the last once all are
  (`Batch::late_notices`, `NOTICES_WAIT`): results still stream as each
  claim finishes. The verdict, reason and best match never depend on
  them.
- **Swift:** `VerifyListener` gains `onNotices(index, notices, errors)`:
  after a claim's `onResult`, at most once, before `verifyEach` returns,
  where its best match's notices or errors changed; both are complete
  sets, to replace `onResult`'s, and a source still out at the limit is
  named as timed out. `verify` takes them into its answer.
- **Swift:** `identify` answers `Identified` (`identification`, `nil`
  when nothing is sure enough, beside `errors` and `usage`) rather than
  `Identification?` (#311).

Added:

- `errors` names every source that failed during a call, once each:
  `verify`'s include a lookup of the claim's identifiers that failed
  where another source found the work, and the asks for its notices; a
  lookup's (`Lookup.errors` in Swift, `errors` and `error_kinds` per
  JSON item) the extras that fill in the work found with `full`
  (notices, Europe PMC, open access, the DOI's registry's check); and
  `identify`'s its lookups and verification, identified or not (#311).
  So no notices with errors isn't "none". The text output warns of
  them. **For hosts:** `errors` can now name a source that was out (or,
  offline, `notCached`) where another found the work; one that re-asks
  the network on any `notCached` in an offline `verify` would ask on
  every view while a source is down. Ask again only where the verdict
  differs from the one kept.

Fixed:

- A work retracted in place (its retraction's notice is its own DOI)
  keeps its retraction's date in `lookup --full`: it was dated by the
  work's own publication ("RETRACTED (2014-08-23 …)" for a 2023
  retraction).

## 0.51.2

Fixed:

- A record's title isn't found in a reference by its numbers alone: a
  manuscript page's margin line numbers ("1 2 … 28") matched a chapter
  list titled "ReferencesChapter 1 … ReferencesChapter 29 References"
  as `title: match`. A title's numbers count only beside one of its
  words ("Cancer statistics, 2020" is as before) (#309).
- `identify` drops a manuscript's margin line numbers (five or more
  lines in a row, each a number alone, counting up by one) before it
  reads the page, so they no longer outrank the title hint (#309).

## 0.51.1

Fixed:

- A reference list pasted from Markdown (`verify --split`, the app's
  paste) no longer takes a heading ("# Review", "## References") or a
  rule ("---") as a reference, or joins one to the reference before it;
  an emphasised "**References**" is dropped like "References".
- `check` given a text or Markdown file says what to run instead:
  `aspero verify --split - < FILE` for a reference list, `aspero scan
  FILE | aspero lookup -` for the identifiers in it.

## 0.51.0

Added:

- `Author.isGroup` (Swift; `Person::is_group`): whether an author is a
  group, for names a source gives whole: "Open Science Collaboration",
  "National Institutes of Health". `family` is absent for a group, and
  for a whole name not known to be either ("WHO") (#302).

Fixed:

- A name OpenAlex prints ending in initials is split: "Seymour CW" is
  family "Seymour" (not "CW"), "Barbarini G" family "Barbarini", and
  "Glenn Hernández P" family "Hernández", given "Glenn". A family name in
  capitals keeps its vowel ("Wei MA", "Chao XUE"). Initials run together
  ("CW") give both letters in the short form, "Seymour CW" (#302).

## 0.50.3

Added:

- `free_copy_besides(work, url)` (Swift; `Engine::free_copy_besides`):
  a work's free copy other than `url`, for an app whose fetch of the
  work's own PDF wasn't the work (another work's PDF, as PLoS's
  correspondence files are, a sign-in or challenge page, a 403). PMC's
  open data is asked as for a work without a fetchable PDF; a work
  without a PMCID, or outside PMC's open-access subset, answers
  `browserOnly` or `noneKnown` (#299).

Fixed:

- A Swift `Work`'s open access, as the app holds it, is what aspero
  reads: a `pdfUrl` the app cleared before `free_copy` was read again
  from the work's full JSON, so PMC wasn't asked (#299).

## 0.50.2

Fixed:

- A DOI split by a line break after a hyphen, read as a space
  ("10.1037//0022- 3514.51.6.1173"), is looked up joined, the hyphen
  kept, as an ISSN's in a DOI is.
- A Cyrillic or Greek letter that looks Latin, inside a Latin word
  ("Perоzo" with a Cyrillic "о"), is read as its Latin twin when
  matching: such a slip made a correct reference not found. Words all
  in Cyrillic or Greek are as written.
- A year with a letter telling an author's works apart, "(2002a)", is
  read as its year.
- A record that swaps a person's given and family names, as Crossref
  does some Chinese names ("Huang Dong", family "Dong", cited "Huang,
  D."), has its authors found as cited: only where the text lacks the
  family name and gives the given name with the family name's initial.

Each was a correct real-2 reference flagged as wrong or not found
(#494, #540, #1012); the 14 red-team corpora's verdicts are unchanged.

## 0.50.1

Fixed:

- A reference's pages as read (`read.pages`) no longer keep what's run on
  to them: "517–528(In press", "418-20;quiz", "21–29.https://…" read as
  "517–528", "418-20", "21–29". A page's own letters stay ("226-232.e1").
  36 claims on the red-team corpora read cleaner pages; no verdict moved.
- A volume and pages dated by month, season or day in their bracket are
  read: Chicago's "22, no. 11 (August, 2007): 1767–1771" (volume 22, not
  the issue's 11, and not "2007" as its page) and "(Fall 2007)", Nature's
  "552, 378–381 (December 2017)". 8 claims on the red-team corpora read
  their volume and pages where they read none or the wrong ones; no
  verdict moved.
- A chapter's pages in Chicago's edited book are read: "In The Book,
  edited by A. Editor, 659–79." Its page is then checked: 6 chapters on
  the red-team corpora read their pages, one with a last page that
  differs from its record's now marked `partial`; no verdict moved.

## 0.50.0

Added:

- Verify progress: each source step says which request it's of (#277),
  so a source asked more than once for a claim (a lookup, then title
  searches) can have each request paired with its answer. Numbered from
  1 within the claim; every step of one request shares it, from asked
  through any waits to answered or failed; a cached answer has its own.
  Engine: `SourceStep::request`. FFI: `SourceStep.request: UInt32`, last,
  defaulting to 0 in the initializer.

Security:

- serde_json 1.0.157, required by every crate (RUSTSEC-2026-0649,
  RUSTSEC-2026-0650): crafted JSON could overflow the stack while being
  parsed, and a `RawValue` read from a map could skip validation. aspero
  parses providers' answers and its callers' input with it; it doesn't
  use `RawValue` itself.

## 0.49.1

Fixed:

- A made-up reference was plausible for a record titled by its author's
  name alone (#289): "A study of nothing at all…" for "nothing", by
  Nothing, the one word counted as both title and author. A name that is
  all its record's title now counts as the author only outside the title
  the reference was found to give.

## 0.49.0

Added:

- Verify progress: a provisional verdict (#278). When every source
  searched but one has answered and the search goes on, the verification
  it would get if that one never answered is said once, with the source
  still out: the verdict a slow source holds up can be shown at once,
  and the result still follows. Measured on the red-team tape first:
  dropping a late source instead would change about 1 in 18 of the
  verdicts it holds. Engine: `Progress::provisional` (a default no-op).
  FFI: `VerifyProgress.onProvisional(index:verification:waiting:)`, a new
  requirement of the protocol.

## 0.48.0

Added:

- MCP over HTTP: an app's own instructions, said after aspero's when a
  session initializes (#285): what its tools are and where to start.
  `Host::instructions(caller)`, asked for each session's key, defaults
  to none; trimmed, at most 2,000 characters, else `initialize` answers
  an error naming the limit. FFI: `McpHost.instructions(caller:) ->
  String?`, a new requirement of the protocol.

## 0.47.0

Added:

- `references_count`: how many works a work cites, from OpenAlex's
  `referenced_works_count` and Crossref's `reference-count` (#282). A
  count of 0, often no list deposited, reads as unknown. In full JSON
  and the FFI's `Work.referencesCount` (last, defaulting to nil); a
  record cached before this has none until it's fetched again.

Fixed:

- A title followed by a bare year ("deep learning 2015") no longer
  searches the year as a title word, which found works with the year in
  their titles and lost the one cited (#279). And a longer title of
  which free text holds only a word or two ("Deep Learning
  Architecture") is no more evidence than a two-word title: it's held
  below plausible as that one is, so it can't outrank the exact title.
- The text reason says "its authors differ", not "differs".

## 0.46.0

Added:

- FFI: progress while citations are verified (#274). `verify` and
  `verifyEach` take a last, optional `progress: VerifyProgress`, which
  hears, for each claim by its index: `onRead` (what was read, once,
  before any source is asked), `onSource` (a `SourceStep`: the source's
  id, whether it's a lookup or a search, and its `SourceState`: `asked`,
  `waiting(seconds:)` for pacing or a retry's backoff, `answered(works:,
  cached:)`, or `failed(failure:)`) and `onCandidates` (the whole ranked
  list so far, after each answer that changes it). A fresh cached answer
  comes as `answered(cached: true)` with no `asked`; everything for a
  claim comes before its result. Existing calls compile unchanged. The
  engine's `verify_batch_with` takes a `Progress` for the same.
- aspero runs in a web page: `crates/wasm` (aspero-wasm, not published)
  exports `verify`, `lookup` and `search` as WebAssembly, asking the
  sources straight from the browser with no server, and returns the CLI's
  JSON or its coloured terminal text. `web/try/` is a page with a
  terminal to try it in (`just wasm` builds it, `just try` serves it).
  The browser build has no cache, uses OpenAlex only with a key the
  visitor types (and then never spends prepaid credit), and leaves out
  PMC's free copies.
  Each source gets the engine's interactive patience (8 s, one retry),
  so a slow source no longer holds an answer for half a minute; it's
  named in a warning instead. `setLog` hands the page aspero's log as it
  happens, and the page's "What it asked" panel shows every request live,
  with a clock on any still waiting.
  The page keeps answers in memory until it's closed or reloaded (up to
  50 MB, least recently used first out), so asking again is instant;
  `--fresh` asks the sources again and `forget` empties it.
- `aspero-store` has `MemoryCache`, a `Cache` in memory bounded in bytes
  (on every target, wasm32 included). The cache tests now run against
  both it and `SqliteCache`, so the two answer alike.
- The docs and the try page link to OpenAlex's page for a free API key.
- The try page is published on GitHub Pages (https://transilluminate.org/aspero/) from each
  release's tag, by a new Pages workflow; the README links it.
- The try page's line editing works as in a text field: ⌥←/⌥→ (Ctrl
  elsewhere) by word, ⌘←/⌘→ or Home/End to the ends, ⌥⌫ and ⌘⌫, Delete,
  Ctrl-A/E/W/U/K, and a click places the cursor; a line that wraps redraws
  cleanly. The README introduces the page near its top.
- The try page remembers the results it has given: the same reference or
  identifier asked again (in either format) answers at once, even when a
  source timed out the first time, until `--fresh` or `forget`. A check
  no source could answer is never kept.

Changed:

- A citation whose first page is the work's but whose last page isn't
  ("436-450" for Nature 521, 436-444) now has its `page` check
  `partial`, not `match`, and the text views say so: `page ~ (it ends
  444, not 450)`. Abbreviated end pages ("436-44"), any dash, supplement
  and section marks, and a record's online pages after its print range
  ("226-232.e1") count as the same last page; a range followed by more
  pages ("418-20; quiz 421") or an online page or article number is not
  compared. The verdict and confidence don't change: indexes often differ
  by a trailing discussion, quiz or blank page, and so do correct
  citations.
- For embedders: the engine's timers, clock and tasks go through one seam
  (native behaviour unchanged), and `aspero-store` links SQLite only when
  not built for wasm32, where `SqliteCache`, `SqliteTape` and the HTTP
  tape aren't available.
- The docs say where `pdftotext` comes from (Poppler: `brew install
  poppler`, or `apt install poppler-utils`).

## 0.45.2

Changed:

- The README is for people now: a caught DOI, a verified citation, a
  search and a reference-list check, each as a terminal picture in colour
  (`docs/img/`, remade from real runs by `scripts/readme-shots.py`), then
  citing and reporting a wrong verdict. The full command tour, settings,
  caching and the OpenAlex budget moved to `docs/advanced.md`; what agents
  and scripts need (what to do per verdict, the JSON, reason codes, exit
  codes, costs) to `docs/llm.md`; the crates, Swift bindings and an app's
  MCP server to `docs/embedding.md`. A test keeps them honest: every
  `aspero …` command in README.md and docs/ must parse, and docs/llm.md's
  tables must match the MCP tools, the reason codes and `--help`'s exit
  codes.

Fixed:

- BibTeX export escapes `~` and `^` in text fields (`\textasciitilde{}`,
  `\textasciicircum{}`): LaTeX read a bare `~` as a non-breaking space
  and stopped at a bare `^`. In `doi` and `url` fields, `{`, `}` and `#`
  are percent-encoded (`%7B`, `%7D`, `%23`), so an unbalanced brace no
  longer ends the field early and a SICI DOI ending in `#` survives
  styles that pass it through a macro. doi.org resolves the encoded
  forms, and reading such a `doi` field back decodes them (#260).

## 0.45.1

Fixed:

- A DOI split by a space after a dot, where a PDF's line break was read
  as one (`10.1016/j. techsoc.2021.101500`), is read whole. The part
  before the space is often a DOI of its own, so such a citation was
  called a mismatch; the joined DOI is now taken when it exists, or when
  the work found by the citation's text has it and matches. A DOI
  printed whole that exists is still taken as meant.
- A DOI that doesn't exist because a line-break hyphen was kept inside
  it (`10.1161/CIRCULA-TIONAHA.115.012345`) is the DOI of the work found
  by the citation's text when that is the same DOI without the hyphen.
- References without a title are found by their place in more styles:
  physics' series letter on the volume ("Phys. Rev. D86, 052001
  (2011)"), a comma after the journal ("J. Phys. Chem. B., 114, 910
  (2008)"), and Chinese GB/T 7714's year before the volume ("J Hazard
  Mater, 2020, 391: 122001"), full-width punctuation included.
- A family name with its initials run in ("Di RossiF, BertocchiM") still
  names its author, and an accent a PDF set beside its letter
  ("Hy¨vonsalo") no longer splits the name.
- Four-digit pages after a volume ("Org. Lett. 8, 2131 – 2134") are no
  longer read as the years cited.
- References copied from a PDF match their records again where the
  page broke their words. A word broken at a line's end ("Com-parison",
  "fic- tion", "cor relation") counts as the record's word when the
  record has it whole, in the title or a name ("Black-well"); a word the
  record hyphenates and the reference doesn't ("Non-communicable") too.
  An accent set apart from its letter ("Ramı ´rez", "Gonc¸alo",
  "Ha ¨ kka ¨", "Rodr� ıguez") reads as the letters. Such references were
  only plausible; now they verify. Two words a record's markup set apart
  ("IP 3", "p p") aren't joined.
- A family name of two names ("Lindqvist Berga") is found when a
  reference cites one of them ("Berga, M. L."); and a trial's record
  whose byline is its group alone ("The … Investigators",
  "Collaborators", "Consortium") no longer counts as other authors than
  the people a reference names. A repository's copy or a letter about
  the trial no longer outranks the article.
- A record that is another work under the cited one's heading is no
  longer taken for it: the same main title with a subtitle that shares
  none of the cited subtitle's words (another paper of a series:
  "Prognosis and prognostic research: what, why, and how?" for "…:
  application and impact …"), or another RFC of the same title ("RFC
  7159" cited, RFC 8259 found). The paper whose subtitle is cited ranks
  first; without it, the verdict is a mismatch, not a plausible match
  naming the wrong paper.
- A dataset's record (PsycEXTRA's, say) no longer verifies a reference
  that names no data: a book of the same title and author ranks above
  it, and alone it is plausible at most.
- A book named in an article's title is no longer plausible as another
  edition of the article cited in its journal, and a book of a
  chapter's title is no longer taken for the chapter cited "In <book>
  (pp. …)", APA's way.
- An old arXiv identifier cited without its archive ("arXiv:0612345"
  for math/0612345) is the work's identifier written wrong: plausible,
  the identifier to check, no longer verified.
- More journal abbreviations are their journals: one ending in a joining
  word's abbreviation ("Curr Pharm Des"), Portuguese names' joining
  words ("Memórias do Instituto Oswaldo Cruz"), a name before a dash and
  a subtitle describing it ("Pflügers Archiv - European Journal of
  Physiology"), and a hyphenated word written whole ("Eur Arch
  Otorhinolaryngol").

## 0.45.0

Added:

- A work's print date beside its date: `issued_print` in the JSON
  (`Work.issuedPrint` for an embedder), when its journal issue is known,
  as precise as the source gives it (`2017`, `2017-02`). It comes from
  Crossref's `published-print`, else Europe PMC's issue date (none for a
  work published online only); where the two differ, Crossref's is
  shown. `issued` keeps its meaning: the
  earliest date, usually online first, which may be a year before the
  print issue. OpenAlex gives no print date, so a work only OpenAlex
  found shows none, except with `lookup --full`, which reads Crossref's
  and Europe PMC's records already and takes it from them (no extra
  request). Stored works without it still read back.
- The cache is rebuilt once (schema 12): cached records gain the print
  date.

Fixed:

- A supplement's page written with its mark after the number is the page
  written with it before: Crossref's "53ii-59" for a Thorax supplement
  article agrees with a citation's "ii53-ii59", and "12S" with "S12".
  Verify's page check and the registry cross-check both read it so. Only
  a roman number or "S" counts as the mark, so "ii53" and "53", or
  "e123" and "123", are still different pages.
- `lookup --full` no longer guesses between two notices on the page
  PubMed cites by reference. Of JAMA's notices at 311:1694, titled
  "Incorrect Author Affiliation" and "Incorrect Language", only the
  first read as a notice, so it was taken as ADJUST-PE's erratum. A
  notice on a page is now taken by its title only when no other record
  there may be a notice (titled with "error", "incorrect", "omitted" and
  the like, or untitled); otherwise it stays listed without a DOI, as
  before 0.44.8.

## 0.44.8

Fixed:

- PubMed's references without a full stop after the journal ("N Engl J
  Med 2002 Sep 19;347(12):955") are dated now, so the notices they name
  are too.
- `lookup --full` names an erratum PubMed cites by reference alone
  ("Erratum in: J Antimicrob Chemother. 2012 May;67(5):1304"), which it
  listed without a DOI. It asks Crossref for that reference in the
  journal (by ISSN) that year or the one before: one cached search per
  such notice. A hit counts only when its journal, volume and first page
  agree and it isn't the work itself. Of several on one page, it takes
  the one whose Crossref record says it updates the work, else the only
  one titled as the work, else the only one titled as a notice
  ("Department of Error"). Seven of eight such errata a user's tool
  listed are named now (JAC 2012;67:1304 is 10.1093/jac/dks039). RE-LY's
  is not among Crossref's first ten hits, and the page's other
  corrections are other articles', so it stays unnamed. The notice is
  dated by its own record where that is earlier. A month or year that
  covers the date known no longer replaces it (the Lancet's 1995-07 for
  1995-07-22).
- `lookup --full` asks Europe PMC by DOI about a record with no PMID or
  PMCID. A notice found by DOI alone then says what it corrects:
  10.1093/bjsopen/zrae034, when Crossref answers, is typed `erratum`,
  with its guideline in `notice_for`. Europe PMC's record is taken only
  where it agrees with the record found: PubMed's record of an erratum
  can give the DOI of the work it corrects.
- `lookup --full` drops a link PubMed makes to a notice when Crossref's
  record of that notice says it updates another work: neither this one
  nor one this work itself updates. On the red-team tape, 111 of
  PubMed's notice links have such a Crossref record. 110 name the work.
  The other is right and stays: a revised statement's correction, where
  Crossref names the 2011 original for both.

## 0.44.7

Fixed:

- An author whose name has no letter in any script is no longer listed:
  the "_ _" Crossref and OpenAlex give as the last author of
  10.1530/EC-18-0154, "- -", "...", ":", a number or an ORCID iD given
  as a name, and Crossref's "&NA;". Initials ("J.") and names in any
  script stay. Records already in the cache keep them until they are
  fetched again.
- `lookup --full` gives a record that names no authors those another
  source's record of the same work names, from the records it asks for
  notices: the TREC Collaborative Group's trial (BMJ 2003), which
  OpenAlex and Crossref list without authors, is the group's, as Europe
  PMC says. verify's merge does the same for two records of one
  version, from a record that names a person, so a citation's authors
  are compared with them whichever record wins: made-up authors of a
  trial Crossref lists without authors are a mismatch now, not
  unconfirmed.

## 0.44.6

Fixed:

- `open_access.free_copy` (the FFI's `freeCopy`) is `browser_only`, not
  `pdf`, for a PDF link on a publisher's site that turns programs away:
  NEJM, JAMA, the Lancet, BMJ, Wiley, Elsevier's ScienceDirect and Cell,
  Oxford Academic, Taylor & Francis, SAGE, MDPI, Hindawi, De Gruyter,
  Thieme, ACS, RSC, the ACM and APS libraries, the AHA's and ERS's
  journals, Annual Reviews, Cairn and eScholarship. Each answered three
  probes on 2026-11-29 with a 403 or a challenge page instead of the
  PDF. These links were about three in ten of OpenAlex's PDF links on
  the red-team tape. `lookup --full` (and the FFI's `freeCopy(work:)`)
  then asks PMC's open data for a work with a PMCID, as for PMC's own
  links, and gives its PDF where PMC has one.
- verify's best match is no longer an older version of the work, or its
  preprint, ahead of the version the citation fits better, when both are
  only plausible or both verified: a newer version naming the one before
  was handled as a notice naming its original. A Cochrane review cited
  as its 2016 update (wild-5 #144) matches the 2016 version, not the
  2015 one, and an Epilepsia article cited with its erratum's page
  (holdout-5 #10) matches the article, not its bioRxiv preprint.
- One notice reported by two sources keeps the more precise date:
  Retraction Watch's day over PubMed's issue month.
- Europe PMC's records carry the errata, retractions, expressions of
  concern and updates that PubMed lists (its comments and corrections):
  "Erratum in", "Retraction in", "Expression of concern in" and "Update
  in" become the work's `notices` (`correction`, `retraction`,
  `expression_of_concern`, `new_version`), and their reverse forms
  ("Erratum for", "Retraction of", …) a notice's `notice_for`. Each names
  the other work by the DOI its reference gives, else by its PMID, so a
  notice Crossref or Retraction Watch also reports is listed once. A
  notice PubMed names by its reference alone (RE-LY's erratum, "N Engl J
  Med. 2010 Nov 4;363(19):1877.") is kept with its kind and date, without
  a `notice`; its journal, volume and page aren't kept. Crossref
  has no notice for 10.1055/a-2863-8314 (ESGE 2026); PubMed lists its
  erratum, 10.1055/a-2881-7411. These come with the records Europe PMC
  already returns: no request is added.
- `lookup --full` asks Europe PMC for PubMed's notices about a work
  another provider answered, when the work has a PMID or PMCID: one
  request for up to 50 works, cached like lookups. `lookup --full
  10.1055/a-2863-8314`, which OpenAlex answers, now lists its erratum.
  Plain lookups and verify ask nothing more.

## 0.44.5

Changed:

- A work found by another work's DOI that its record carries is named by
  the DOI asked for: `canonical_id` (the FFI's work id) is that DOI, and
  it comes first among the work's DOIs in `ids`. OpenAlex answers the
  2005 Lancet CRASH trial's DOI (`10.1016/S0140-6736(05)66552-X`) with
  its record of a 2026 CRC Press chapter reprinting the paper, whose
  DOI `canonical_id` used to give. This holds for a lookup and for
  verify's best match on a cited DOI. Two DOIs of one work's versions
  keep the published version's DOI as before: a preprint's or a
  dataset's DOI beside the article's, a numbered version, a part, or one
  DOI spelled two ways. A lookup by a PMID, a search hit, or a work
  verified without a DOI is named as before. A caller that keys stored
  works by `canonical_id` gets a new key for such a work.

Fixed:

- A lookup by an article's DOI that OpenAlex answers with its record of
  another work, a reprint carrying the article's DOI, serves Crossref's
  record of the DOI asked for. This applies when Crossref's records of
  the two DOIs show two works (two of date, volume and page differ) and
  OpenAlex's record differs from the article's. The CRASH trial's
  lookup was typed `chapter`, with the chapter's container and pages. It
  is now The Lancet's article, with OpenAlex's id and cited-by count. A
  record that agrees with the DOI's own record stands as before.

## 0.44.4

Fixed:

- A correction, retraction notice or expression of concern carries no
  abstract from OpenAlex. A notice has none, and OpenAlex's text for one
  is read off a page or PDF it shares with other items: for a JAMA
  correction ("Error in Table", 10.1001/jama.2020.20143) it served 1,577
  characters of a letter printed beside it. A lookup's record of a notice
  and its search hit now have no abstract from OpenAlex, nor does
  `--abstract` take one from it; Crossref's and Europe PMC's, deposited
  with the notice, still stand. A record is a notice by its title, or by
  the work Crossref says it corrects or retracts; OpenAlex's `erratum`
  type alone doesn't make one, as it gives that type to some articles.
  Records already cached are judged the same way, so the cache is kept.
- A title naming only the parts of an article it corrects ("Error in
  Table", "Errors in Abstract and Results", "Incorrect Data in: …",
  JAMA's) marks a correction notice, as "Correction to: …" does.

## 0.44.3

Fixed:

- A Cochrane review's version is credited to its own authors. OpenAlex's
  record of `.pub5` ("Glucocorticoids for croup in children", 2023),
  merged with the review's earlier versions, names `.pub4`'s 2018 team.
  Where OpenAlex's record shows it merges two works, its year is none of
  Crossref's for the DOI (as 0.44.2 dates it) and it names other authors,
  Crossref's record of the DOI wins for who wrote it and its title: a
  lookup serves Crossref's record, keeping OpenAlex's work id, cited-by
  count and free copy, and verify's merged work takes its authors and
  title.
- Two versions sharing one cache file no longer wipe each other's cache.
  The CLI and an embedder use the same default path, and each dropped and
  rebuilt the cache whenever it found the other's schema version, so with
  one upgraded first neither kept its cache for long. A version that finds a newer schema now
  leaves the file alone and runs without its cached answers (said at debug
  level), still sharing its request pacing and spend accounting; an older
  schema is still dropped and rebuilt.

## 0.44.2

Added:

- A Cochrane review's id given on its own (`CD001955.pub5`, or
  `CD001955` for the first version) is looked up as its DOI
  (`10.1002/14651858.CD001955.pub5`). It isn't read from a citation's
  text, where it is the review's page.

Fixed:

- A Cochrane review's version is dated by its own record. OpenAlex merges
  a review's versions into one work dated by the earliest, so `.pub5`
  ("Glucocorticoids for croup", 2023) came back as issued in 2011, with
  `disagreements` saying Crossref has 2023. Where OpenAlex's record shows
  it merges two works (another version's or work's DOI under its own
  prefix, or two PubMed records) and its year is none of Crossref's for
  the DOI, Crossref's date stands, in lookups and in verify; OpenAlex's
  year is kept among the work's other years, so a citation's year matches
  as before. Other records keep their earliest date, mostly the
  online-first one.
- A work's free copy is no longer another version's: OpenAlex offered
  `.pub4`'s PDF for the Cochrane review's `.pub5`, so a tool fetching
  `open_access.pdf_url` got the superseded version. A copy whose link names
  another `.pubN` version of the work's DOI gives way to the work's next
  free copy (PMC's, here), or the work isn't known to be free. `free_copy`
  (and the FFI's) drops such a link from a work kept from an earlier
  lookup, and asks PMC. Other DOIs in a link still count as the work's
  copy: a repository's copy has the repository's DOI. The answer cache is
  rebuilt once, for OpenAlex's records to be read again.
- `scan` no longer reads a DOI ending its line on into the next line's
  `key:` label. In Markdown frontmatter, `doi: 10.1136/gutjnl-2017-315909`
  followed by `pdf_url: https://…` gave the DOI
  `10.1136/gutjnl-2017-315909pdf_url`, and `…/kel163a` followed by
  `doi: …` had `…/kel163adoi` as its alternative. A line starting with a
  word directly followed by a colon (a YAML key, `PMID:`, `url:`) never
  continues a DOI or link on the line before, in `scan` or in
  `split_references`. A PDF's DOI wrapped mid-suffix is rejoined as
  before.
- A DOI whose OpenAlex record is another year's work is served as
  Crossref's record. `10.1093/ejcts/ezag193`, the corrigendum to the
  2025 ESC/EACTS valvular guideline (2026), came back as the 2021
  guideline's corrigendum (2022), with that one's free copy: the titles
  differ only in the year. Where OpenAlex's and Crossref's titles for a
  DOI each name a year, not the same ones, and the dates share no year,
  Crossref's record wins, as it does where they disagree on two of date,
  volume and page, in lookups and in verify; OpenAlex's free copy and
  other identifiers go with it. GLOBOCAN 2024 (`10.3322/caac.70090`),
  served as GLOBOCAN 2020, is fixed too.
- An identifier with a footnote mark glued to its end
  (`https://doi.org/10.1109/ICSE43902.2021.00140†`) is read without it:
  daggers, `§`, `¶`, `‖`, asterisk look-alikes and superscript digits come
  off every kind, as trailing sentence punctuation does, so the DOI is
  looked up rather than reported as one that doesn't exist (wild-6 #404,
  #411, #414 and three more from the same answer). `#` and `+`, which can
  end a SICI-style DOI, stay.
- A citation whose only identifier is an ISBN that Open Library doesn't
  know, beside a book the citation otherwise matches, is plausible with
  the ISBN named, not a mismatch saying the ISBN doesn't exist: the
  catalogue misses many real books (a WHO guideline's, wild-6 #207).
- An identifier's work with the title cited, no authors to compare (a
  record without them, a corporate author) and only the year different
  is plausible, its year named, not a mismatch: a preprint dated by its
  journal version (wild-3 #931), a guideline's Bookshelf record (holdout-5
  #99).
- A chapter cited by its DOI is no longer a mismatch because the book it
  is in matches the citation too: the book a chapter's citation names is
  not another work it points at (wild-6 #597, an IPCC report's chapter).
- A paper listed by its identifier beside a short label for it, as a
  model's list of papers gives them ("Gated SAEs: 2404.16014",
  "Lookahead Decoding | 2402.02057", "DESI DR2 BAO (arXiv:2503.14738,
  2025)"), is plausible, its title to check, where it was a mismatch
  saying the identifier is another work's: every word of the label is a
  word of the work's title, its acronyms written out. A label with words
  of its own ("DESI 2024 III" beside DESI 2024 VI's identifier) is still
  a mismatch.
- An acronym may take both initials of a compound word ("SAEs" for
  "Sparse Autoencoders"), so a title written with one ("SAEs Do Not Find
  Canonical Units of Analysis") is the title.
- A title reworded is plausible, not verified, even beside the work's DOI
  or place, when its words are dropped in one place and others put in
  another ("… and birth outcomes" for "… and the risks of low
  birthweight and preterm birth"), when a quoted title is reworded, or
  around a "vs." (wild-6 #14, #130, #653). A title misspelt, abbreviated,
  given without its subtitle or a leading article, or a formula printed
  spaced ("B F 3") is still verified.
- A title without its opening words, the ones the rest depends on
  ("Additional strengthening of …" for "The effect of additional
  strengthening of …"), is plausible, the title named (wild-6 #49). A
  leading article dropped, or a main title dropped before its subtitle,
  is still verified.
- A journal is read in two more places, as one possible reading: before a
  note in square brackets ending the reference ("Caries Res. 2014 [year
  and volume to verify]."), and between the year and a quoted title
  ("(2024), PNAS, \"…\""). Another journal there makes the citation
  plausible, the journal named (wild-6 #145, #592).
- A book whose record lists more than one author, cited with a co-author
  it doesn't have, is plausible, the authors named (wild-6 #267). A book's
  record listing one author may list only the first, and is still not
  held against the others cited.
- A title quoted by its opening words beside the work's whole byline
  (two names or more) and year is now plausible without the journal
  named too ("Kraft & Falken, \"A Blueprint for Scaling Tutoring\"
  (2021)", wild-6 #594).
- An organisation's report found by its whole title, cited without the
  organisation, no longer reads what stands before the title as another
  byline ("Pakistan Country Economic Memorandum: From Swimming in Sand …"
  for the World Bank Group's report, wild-6 #600): plausible.
- An era marker beside a year in a record's title ("The Paston letters,
  A.D. 1422-1509") is no word the citation lacks (wild-6 #347).
- A real work cited with an error, found but scoring below plausible, is
  a mismatch naming what differs in two more cases: a title of four
  content words or more, given whole, with no one named and only the year
  wrong, for a record that names its authors (wild-6 #710); and the whole
  byline with such a title nearly the work's and the year wrong (wild-6
  #108). They were not found.
- A quoted title that is the work's main title with one word put in
  place of one ("'The political economy of coal in Germany'" for "… in
  Poland: Drivers and barriers …") is partly the work's: plausible beside
  its authors, year and journal (wild-6 #464).
- Books are searched by their titles more often (wild-6 #92, #247,
  #265, #347, #519, #677, #217): an edition after the title ("…, 4th
  ed.") is no editors' byline and no part of the title; nor are authors
  named after it ("… by Richard Twycross and Andrew Wilcock"), its
  translators or editors outside brackets (", translated by …"), a family
  name alone before a title with an article ("Snowdon, The Spirit Level
  Delusion"), an editor's byline ("James Gairdner, ed., …"), a note's
  place, publisher and page ("(Paris: L'Harmattan, 2001), [page]") or
  organisations listed before a colon ("HPA / College of Radiographers /
  RCR: …"); a one-word sentence opening a title ("Italiano. Antico e
  nuovo") is the title's first part.
- A book's guessed title is searched beside a citation matcher's hit
  that shares only part of it, when a title search is left ("The Spirit
  Level Delusion" beside a namesake's "Spirit Level", wild-6 #265).
- An abstract rebuilt from OpenAlex's word index is no longer served when
  the index has lost words: the text read on across the gaps, dropping
  numbers and words mid-sentence (the ACG 2015 colon ischaemia
  guideline's ran to 25,000 characters with 636 words missing). Nor is
  one over 10,000 characters, which is a full text or a page rather than
  an abstract. Either way `--abstract` looks for one at the other
  providers (Crossref, then Europe PMC). The cache is rebuilt once, so
  records stored with such an abstract are read again.

## 0.44.1

Added:

- The pinned contracts ship as release assets, for embedders to pin and
  test against: `tools.json` (the MCP tool list as served: names,
  descriptions, input and output schemas), `stored-v1.jsonl` (a stored
  `reasonJson` per reason code, and `workFromJson` examples including the
  pre-0.35 `updates` form, each with what it reads back as) and
  `diagnostics-v2.jsonl` (a sample line of each diagnostics event shape,
  with its parsed fields), beside `aspero_ffi.swift`, which is now
  committed and checked in CI, byte for byte the asset. They live in
  `contracts/` (DESIGN "Seams and contracts"); DESIGN also gains a
  "Words" glossary for the FFI and one list of the host-tool bounds.

Fixed:

- The wrong-verdict issue form offers `unverifiable`, so a `verify
  --report` link for an unverifiable result fills in its verdict; a test
  now checks the form against every verdict the engine gives.
- Reading a .docx no longer spends time quadratic in a tag's attributes
  (quick-xml 0.41, RUSTSEC-2026-0194), so a crafted document can't pin a
  core. rmcp is 3.9.0 (RUSTSEC-2026-0462, in its HTTP client, which aspero
  uses only in tests), and url is 2.5.9 (RUSTSEC-2026-0592, a stack
  overflow in `Url::origin()`, which aspero doesn't call).
- The CLI's third-party notices (`aspero licences`) cover every platform
  it's released for: the Linux builds' three extra crates (rustls-native-certs,
  openssl-probe, linux-raw-sys, all MIT, Apache-2.0 or ISC) were missing.
  The FFI's notices name both Apple targets. cargo-deny now checks licences
  too, against the texts the notices can hold.

## 0.44.0

Added:

- A host tool's result can carry images (#223, an embedder's ask): a
  document's page as it's drawn, or a crop of one figure, for the agent to
  look at. aspero sends the text first, then one MCP `image` content per
  image (base64 `data`, `mimeType` `image/png` or `image/jpeg`), in order;
  `structuredContent` is unchanged. Each image's bytes must start with its
  type's signature (PNG's 8-byte header, JPEG's `FF D8 FF`); at most
  3,932,160 bytes (3.75 MiB) an image, so its base64 stays within the 5
  MiB agents commonly allow, and at most 4 images and 8 MiB a result. A
  result past any of these fails as `failed`, its message naming the
  limit; nothing is cut short. aspero doesn't decode, resize or
  recompress images: draw them to size (about 1,568 px on the long edge
  suits a page). The `tool` event gains `images` and `image_bytes` at its
  end, for a host tool that answered with images; the bytes are never
  logged. `McpActivity` is unchanged, and so are stdio and the CLI. In
  Swift:
  ```swift
  // Before
  public struct HostToolResult {
      public var structured: String
      public var summary: String
      public init(structured: String, summary: String)
  }
  // After: existing calls compile unchanged
  public struct HostToolResult {
      public var structured: String
      public var summary: String
      public var images: [HostToolImage]
      public init(structured: String, summary: String, images: [HostToolImage] = [])
  }
  public struct HostToolImage {
      public var data: Data
      public var kind: HostImageType
      public init(data: Data, kind: HostImageType)
  }
  public enum HostImageType { case png, jpeg }
  ```
  Rust: `http::HostOutput` gains `images: Vec<HostImage>` (a minor
  release: struct literals need it), with `http::HostImage`,
  `http::ImageType`, `http::MAX_IMAGES`, `http::MAX_IMAGE_BYTES` and
  `http::MAX_RESULT_IMAGE_BYTES`.

## 0.43.1

Fixed:

- Books cited without an identifier are searched by their title more
  often (wild-5's missed books). The title read from a reference's layout
  no longer is its publisher ("Christensen, C. M. (1997). The Innovator's
  Dilemma. Harvard Business School Press." searched for the press), an
  identifier ("ISBN-13: …", "doi: …"), a byline's initials and given name
  ("Connor, W. Robert."), or a note naming an editor or translator ("(ed.
  G. S. Koby)"); a publisher after a comma ("…, Columbia UP") and a count
  of volumes ("…, 4 vols") are left out of it.
- A reference listed as "Name, Title, Publisher, City Year", as Italian,
  Spanish and French ones are ("Cesare Mori, Con la mafia ai ferri corti,
  Mondadori, 1932"), is searched by its title, not the whole reference.
- The title read from a reference's layout is searched beside the
  citation matcher's runs unless one of the runs searched is the title; a
  run past the two searched no longer keeps it out.
- A university press ("Oxford UP, 2002") is no longer read as a person
  the book's record lacks: such a book cited without its author was a
  mismatch.
- Open Library searches leave out the lone "s" a possessive leaves when
  its apostrophe is taken out ("the innovator s dilemma"): Open Library
  wants every word found, so it found only records with an initial "S".
- A title cut off at its end, the rest dropped without "…" and not at a
  subtitle ("… Suicide Rates Among U.S. Adolescents After 2010" for "…
  After 2010 and Links to Increased New Media Screen Time"), is no longer
  verified, even beside the work's DOI or its journal, volume and page:
  plausible, its title to check. The words dropped may carry what the work
  found. A subtitle dropped, or a cut marked "…", still verifies.
- A title given in its own field (a structured claim's, BibTeX's or RIS's)
  that is reworded, not misspelt, is plausible even beside the work's DOI
  or its journal, volume and page (an RIS record's `TI` rewritten). The
  modifier letter apostrophe some records print ("womenʼs") now reads as an
  apostrophe, so those titles match as cited.
- A journal is read in two more places, as one possible reading: named
  without a stop before the year ending the reference ("… in India. Popul
  Space Place 2018."), and after a quoted title, ended by a comma, before a
  note in lowercase ("\"…,\" BSERT, a follow-up on remedies."). A journal
  article cited so in another journal is plausible, the journal to check,
  not verified. Publishers, conferences and a book's "In …" aren't read
  so.
- A title with a word put in place by its opposite ("Southern Ireland" for
  "Northern Ireland", "Lose" for "Save") is reworded, not misspelt, however
  close the spelling: plausible, never verified.
- An author's umlaut written out ("Zanetti-Daellenbach", "Mueller") or not
  ("Zanetti-Dällenbach", "Müller") is the same name, for names of five
  letters or more.
- A book's record, where the citation quotes a chapter's title before the
  book's and names its editors (MLA's "“Learning to Curse.” First Images
  of America, edited by …"), is the book holding the work cited, not it:
  plausible at most, so the chapter's own record ranks first.
- Journal references without a title, written as chemistry's ACS style
  writes them ("Mahal, Yarema & Bertozzi. Science 1997, 276, 1125-1128.",
  "Blackman, Royzen & Fox, JACS 2008, 130, 13518"), are now read and
  verified by their journal, volume and first page; before, only their
  year was read and they weren't found.
- A journal with a possessive, abbreviated without its apostrophe ("J
  Midwifery Womens Health"), is now the journal ("Journal of Midwifery &
  Women's Health"), so such references verify at their place.
- A reference without a title that names an author the work lacks
  ("Laughlin, Baskin, Agard & Bertozzi. Science 2008, 320, 664") is now
  plausible, not verified, as one with a title already was.
- A work cited by a quoted part of its title, its opening words or its
  subtitle ("Death by a thousand cuts" for "Insect decline in the
  Anthropocene: Death by a thousand cuts"), beside its authors, year and
  journal, is now plausible, not not found or another work of that name.
- Prose opening with a pronoun ("He later returned to the topic …") no
  longer reads it as an author's name.

## 0.43.0

Added:

- An app serving the MCP tools can say which works it already holds (#210,
  an embedder's), so agents don't propose, add or fetch what the user has.
  `search`, `citing_works` and `references` hits, and `analyse`'s probably
  missing and related works, carry `held: true` when the app holds them
  (absent otherwise); their text marks each "(held)" and ends with a
  count ("2 already in the app's library (held)."), and the server's
  instructions say what it means. aspero asks once per result, with every
  identifier each work carries (`doi:…`, `pmid:…`, `openalex:W…`, the
  canonical first), so a work the app keeps under another of its ids still
  matches; the app answers from its own data, so it costs nothing. If the
  app doesn't answer within 5 seconds, nothing is marked. An app that
  doesn't say, stdio and the CLI change nothing.
  In Swift, a new protocol, passed to `start` (a UniFFI callback interface
  can't give a new method a default, so it isn't a method on `McpHost`;
  one object may conform to both):
  ```swift
  // Before
  McpServer.start(aspero: Aspero, config: McpServerConfig, host: McpHost? = nil)
  // After: existing calls and McpHost conformances compile unchanged
  McpServer.start(aspero: Aspero, config: McpServerConfig, host: McpHost? = nil,
                  holdings: McpHoldings? = nil)
  public protocol McpHoldings: AnyObject, Sendable {
      func held(works: [[String]]) async -> [Bool]
  }
  ```
  Rust: `http::Host::held` (default: `None`), `aspero_mcp::Holdings`,
  `Tools::call_holding` and `http::HELD_TIMEOUT`.
- `McpActivity.estimateOnly` (#211): an `analyse` call with
  `estimate_only` only estimated what a run would cost, so an app can say
  "estimated an analysis of 3 works" rather than "analysed 3 works"
  without reading the summary. False for every other call.
  ```swift
  // Before
  McpActivity(keyName:tool:summary:isError:costUsd:error:errorMessage:query:count:)
  // After: last, defaulting to false, so existing code compiles
  McpActivity(keyName:tool:summary:isError:costUsd:error:errorMessage:query:count:
              estimateOnly: Bool = false)
  ```
  Rust: `http::Activity::estimate_only`.

Changed (for an embedder: the MCP tool list):
- The search output schema (`search`, `citing_works`, `references`) names
  `held`, and `analyse`'s says its works may carry it. Wording trimmed
  elsewhere to pay for it: the list is 27,907 characters (27,959 before),
  under the 28,000 a test holds it to (#157).

Fixed:

- Text read from a citation is searched for, never obeyed as query syntax
  (#195). At OpenAlex, a keyword row's `|`-separated cells are searched
  as alternatives with the empty ones dropped (a table row's `… |
  10.1136/… | 27660368 |` was a bad request, "empty OR operand"; any cell
  may name the work: "Nudge | Richard Thaler & Cass Sunstein | Yale
  University Press | 2008" now finds the book), a filter's `|` is a
  space, an upper-case `AND`, `OR` or
  `NOT` is a word ("NOT ALL SEPSIS IS THE SAME" found 25,701 works
  without the paper), and an unmatched quote or bracket is dropped: in
  keywords, titles, authors and journal names. At DataCite, Europe PMC
  and Open Library, an upper-case `AND`, `OR` or `NOT` in keywords or a
  title is a word too. A query tree's own any, all and none are still
  operators.

## 0.42.1

Fixed:

- The MCP `analyse` tool's result lists every stop at its top level, each
  named by what it stopped (`"analysis": "related"`, or `"seeds"` for
  resolving them), and its summary names the analyses not complete. Before,
  `complete` was false with the top-level `incomplete` empty, the reason
  only inside the analysis (an embedder's agent saw no why).

## 0.42.0

Added:

- An MCP tool, `analyse` (#60): the analyses `aspero analyse` runs, for a
  set of works given by identifier: probably missing works, related works
  (by co-citation and coupling), retracted references and odd ones out.
  `estimate_only` says what a run would cost, free; a run spends within
  its `budget` (default $0.02) and what's left of the session's, and says
  when it stopped early (`complete`, `incomplete`). Works come lean: id,
  title, year and citation count, and which seeds cite them.

Changed (for an embedder: the MCP tool list):
- The tool list has an eighth engine tool, `analyse`, after `references`:
  about 1,100 characters more, near the 28,000 a test holds the list to
  (#157). A host tool named `analyse` now fails the server's start
  (`ToolNameClash`).
- A lean `search`, `citing_works` or `references` hit gives its authors by
  name alone, the first three, with `authors_more` counting the rest
  (before: the first five, each `{name, orcid, openalex_id}`). About 30%
  smaller a hit on recorded OpenAlex searches. `lookup`, `verify`,
  `identify` and `full: true` still give authors' ids. The CLI's JSON is
  unchanged.
- A fetchable PDF for free copies on PubMed Central (#204). `lookup
  --full` now contacts one new host, PMC's open data on AWS
  (`pmc-oa-opendata.s3.amazonaws.com`), for a work with a PMCID whose free
  copy is only a PMC or Europe PMC page: one request for a work PMC's open
  data hasn't, two for one it has. The request carries only the PMCID, no
  key and no contact address. Where PMC counts the article open access,
  `open_access.pdf_url` becomes the PDF there and `source` becomes `pmc`;
  status and licence stay as they were. Author manuscripts have no PDF
  there. A retracted article keeps its PDF; its retraction notices say so.
  Plain `lookup`, `verify`, `check`, `search` and MCP's `lookup` never
  contact it.
- `open_access.free_copy` in the JSON: `pdf` (a `pdf_url` a program can
  fetch, as far as is known), `browser_only` (free to read, but only as a
  page or through a PDF link that turns programs away, as PubMed
  Central's and Europe PMC's do) or `none`. The terminal's "Free copy"
  line and table column follow it.
- FFI: `OpenAccess.freeCopy` (a `FreeCopyKind`: `pdf`, `browserOnly`,
  `noneKnown`; optional and last, so existing Swift compiles), and
  `Aspero.freeCopy(work:patience:cancel:)`, the one FFI call that asks
  PMC's open data, for an app about to fetch the copy. `lookup` with
  `full` doesn't ask. Rust: `Engine::free_copy`, `Extras::free_copies`,
  `EngineBuilder::free_copies` and the new `aspero-pmc` crate.

Changed:

- Every diagnostics event is now its name and then `key=value` fields,
  as DESIGN's "Diagnostics events" describes; before, about twenty
  warnings and notes had a sentence as their message ("MCP server
  listening on 127.0.0.1 port=23130" is now `mcp_listening
  host=127.0.0.1 port=23130`; "skipped a record that doesn't decode" is
  `record_undecodable`). An embedder's log reader takes the first word as
  the event's name. A new CI gate, `scripts/event-names.py`, keeps it so.

## 0.41.0

Changed (the diagnostics contract: an embedder's log parser needs
updating):

- The contract events (`request`, from the network and from the cache,
  `call`, `tool` and `retry`) carry a schema version first: `v=2` (#202).
  A line without `v` is the earlier form. Within a version fields are
  still only added at the end; a change in meaning bumps `v`.
- `status` is only ever an HTTP code, absent where no response came. Why
  a request failed or has no code is a new field, `error`, right after
  `status`: `timeout`, `dns`, `refused`, `reset`, `connect`, `body`,
  `network`, `cancelled` (with its `why`, as before), or an error's kind
  (`not_cached`, …). An HTTP error response has both: `status=503
  error=server` (404 `not_found`, 429 `rate_limited`, any other code
  `server`). Before: `status=timeout`, `status=cancelled`.
- Answers from the cache have no `status`: `cache=hit`, or `cache=stale`
  with `error=<kind>` or `error=offline` (before: `status=none`,
  `status=<kind>`). `retry` says `status` (a server error's code) and
  `error` the same way, and the warnings and the two daily-cap notes that
  put a kind in `status` put it in `error`.
- `outcome` on `call` and `tool` is `ok`, `cancelled` or `error`, and a
  failure's kind moves to `error`, right after it (before:
  `outcome=timeout`; now `outcome=error error=timeout`). So `error` means
  the same on every contract event.

## 0.40.0

Changed:

- In Swift, `CitedField` gains `publisher`, last (#200, an embedder's
  ask): a book cited with a publisher neither its record nor its editions
  name (0.39.4) no longer reaches the app as `journal`. A `switch` over
  `CitedField` without `default` needs one more arm. Stored reasons write
  it as `"publisher"`; an older build reads such a difference as none.

## 0.39.4

Fixed:

- A book cited with a publisher none of its editions names ("Yapko, M. D.
  (2013). Treating Depression With Hypnosis. Palgrave Macmillan." for
  Routledge's book) verified. When its record doesn't name the publisher,
  the book's editions are read at Open Library (the book's work, found by
  its title and first author: one or two requests, cached), and when
  neither they nor the record name the publisher, it is plausible, its
  publisher named: in JSON, a difference of the new field `publisher`
  (through the FFI, `journal`: a book's container). Names compare by their
  own words, initials ("OUP") and publishing groups (CRC Press and
  Routledge, Clarendon Press and Oxford University Press). It takes an
  edition of the year cited (or one off it), and at least three editions
  naming a publisher, or one and the book's record naming another; a book
  Open Library lacks, or a failed request, leaves the verdict as it was
  (holdout-6 `w:book-wrong-publisher`). Only a publisher of a known
  publishing group is held against a book of another known group (Palgrave
  Macmillan cited for Routledge's book, Elsevier for Springer's): a smaller
  press may be one a group bought or reissues, or its co-publisher, so
  "Acumen" for the Taylor & Francis record of an Acumen book, or "UCL
  Press" for Routledge's reissue, asks nothing and stays verified. A
  subtitle the record lacks is no publisher as far as its end ("…in Kerala,
  India (1999)").

## 0.39.3

Fixed:

- A book cited by its ISBN, its title and year the ISBN's record's, was a
  mismatch when another edition of it matched the byline better ("Rang &
  Dale's Pharmacology | Ritter, Flower, Henderson, et al. | 9th (2019) |
  978-0702074486", wild-4 #322 and #325): the verdict named the other
  edition. Another edition of the same book, with an author in common, is
  no reason to call the cited ISBN another work's; it is plausible or
  verified on its own record. An ISBN of another author's book, or of a
  book with another title, is still a mismatch.
- Names printed with degrees and honours after them, as Open Library
  prints some ("James M. Ritter DPhil FRCP FBPharmacolS FMedSci",
  "Arthur J. Atkinson Jr."), were read with the last degree as the family
  name, so the authors cited didn't match. The family name is now the one
  before them.
- A DataCite search for text with a `/` in it ("Class Professional
  Publishing / AACE", "perovskite/silicon", a DOI written in the text)
  failed as a bad request, or, with two, found nothing: DataCite reads the
  escaped `\/` aspero sent as a regular expression's start. A `/` in
  text, an author, a title or a search tree's term now goes to DataCite as
  a space, which it splits words at anyway.

- A journal read from a reference right after the work's title is taken
  whole, not as the record's name cut short, so a sister journal named
  there is another journal: "Hand Therapy" for the Journal of Hand Therapy,
  "Healthcare" for the International Journal of Environmental Research and
  Public Health (holdout-5 `w:sister-journal`). Plausible, the journal
  named.
- A preprint's DOI cited with its journal version's name and place
  verified when the journal had a subtitle listing words with commas
  ("… Journal of Experimental Psychology: Learning, Memory, and Cognition,
  50(8), 1199–1219. https://doi.org/10.31234/osf.io/q4fvs"; holdout-5
  `w:preprint-as-journal`), which was not read as a journal, or when the
  merged record of the two gave no volume. Such a name is read, and a
  record named in a journal is placed there: plausible, the preprint
  server named. A journal renamed around its acronym, cited by its new
  name ("OTJR: Occupation, Participation and Health" for The Occupational
  Therapy Journal of Research), is still the record's.
- A preprint cited with its journal version's title, a subtitle added and
  an article left out ("Quantifying Online News Media Coverage of the
  COVID-19 Pandemic: Text Mining Study and Resource" for "Quantifying the
  online news media coverage of the COVID-19 pandemic"; holdout-6
  `w:journal-as-preprint`), verified: the title was only found word for
  word. It is now found with an article given or left out, and the words
  added are another title's: plausible, the title named.
- A paper cited at a sister conference verified when the conference's
  acronym could be spelt from the record's proceedings with its
  publisher's initial ("ICC" for the "IEEE Global Communications
  Conference"; holdout-6 `w:wrong-conference`), or when the meeting was
  named only by its society (SIGCOMM for an Internet Measurement
  Conference paper; holdout-5). A publisher's name gives an acronym no
  letter, and SIGCOMM and IMC are now told by name: plausible, the venue
  named. A proceedings' own record, its title the venue a reference names
  and cited at a page, is no longer offered as the paper.
- A Cochrane review's versions are told apart by what a citation gives
  (holdout-5 and holdout-6 `w:cochrane-old-version`). A superseded
  version's record merged with its newer version's (OpenAlex's) no longer
  takes the newer version's year as its own when its own DOI is cited, and
  a newer version's record, which names the version it supersedes, cited
  with another of its authors first (the earlier version's byline) is
  plausible, and so is one cited by the identifier of the version it
  supersedes, though a merged record carries both (its identifier named).
  What the records of one version say of the versions before and after
  it is weighed whichever record is kept.

- A book cited as first appearing in the year of a later edition
  ("Firth, J. R. (1969). Papers in
  linguistics, 1934-1951. Oxford University Press. (Original work
  published 1969)" for a book out since 1957, or a 1945 printing labelled
  "(1st ed.)" of a 1929 book) verified, because the edition cited exists.
  It is now plausible, its year named, the first edition's given. The
  year is read from "(Original work published …)", "originally
  published", "first published" or, beside "1st ed." or "first edition",
  the year cited. It takes a record of the book (any found, same title
  and authors) holding the edition cited and one more than three years
  earlier: first years within a few years (UK and US editions, a
  catalogue's slip) stand (holdout-6 `w:book-edition-year`). A reprint
  cited with its original's year still verifies.

## 0.39.2

Fixed:

- A book's chapter cited as a journal's article, its book named as the
  journal and an invented volume given as a journal's, without an issue
  ("Nagatomo, J. (2014). Life after Migration. Migration as Transnational
  Leisure, 33, 128–178."), is plausible, its volume named: a chapter is in
  no volume of that shape (holdout-6 `w:chapter-as-article`). A series'
  chapter at its real volume still verifies: labelled ("Lecture Notes in
  Computer Science, vol. 9351"), named as a series ("Advances in
  Experimental Social Psychology, 35, 53–152"), or named by its DOI. A
  chapter's record placed in its publisher's collection ("BRILL eBooks",
  OpenAlex's) is placed in its book when another record of it names the
  book, so the venue cited is checked whichever record is kept.
- A retracted article cited by its title, matched as well by its
  retraction notice titled the same (Taylor & Francis's are), verified as
  the notice, without saying the work was retracted (holdout-1 #721). The
  article itself is now the match, with its retraction; when only the
  notice is found, it carries the retraction, naming itself as the
  notice. A claim citing the notice ("Retraction of: …") is unchanged.

## 0.39.1

Fixed:

- Two panics in 0.39.0, found by fuzzing, both on text of other
  scripts where an ASCII form was expected: a bracketed year whose first
  four bytes split a character ("(200\u{ad}9)", a soft hyphen) after a
  byline and title, and a record's title ending in a dash and "edition"
  ("… — edition"). Either stopped a `verify` of the claim (as an
  `internal_error` since 0.39.0, not the whole batch).
- An abstract OpenAlex read off a publisher's landing page, its author
  list, affiliations and links and all (Wiley's, the ACP journals',
  "Volume 154, Issue S1 p. 3-31 … Search for more papers by this
  author"), is no abstract: the work has none from OpenAlex, and another
  source's is used if one has it. A page footer run into a real abstract
  ("…Received 18 September 1952DOI:https://doi.org/…©1952 American
  Physical Society") is cut off. About 1 in 1,000 of OpenAlex's
  abstracts on the red team's tape.

## 0.39.0

Changed:

- `aspero lookup`'s text says when a free copy is a page with no file
  link known ("Free copy (green): … (a page; no file link known)"): a
  repository's record may hold no file. `lookup --help` now says so for
  the JSON (`open_access` without `pdf_url`), and that a work's date is
  `issued` ("2016-07-04"; there is no separate `year`).
- A bug that panics while verifying one claim no longer stops the rest
  of a batch: that claim is `unverifiable`, with the new reason
  `internal_error` and the panic's message in `reason_text` (please
  report it), and the others are verified as usual. The CLI's
  `aspero verify` batches, the MCP `verify` tool and an embedder's batch
  call all get this. In Swift, `Reason` gains the case `internalError`,
  so a `switch` over it without `default` needs one more arm; a stored
  reason reads back as it was written.

Fixed:

- A cited identifier that is the work's, beside its authors and a year
  that isn't wrong, is plausible (the title to check) when the words
  where its title would stand are something else: a trial's label
  ("AReSVi-006 (GSK, RSVPreF3 OA): …"), a description, or a short form
  ("Hash Layers (Roller et al.) | 2106.04426"). It was a mismatch: the
  work's title, looked for in the text, wasn't there (wild-4, 20 rows).
- A cited identifier and the exact place it names (journal, volume and
  first page) that agree are plausible when the title or the byline
  differs ("Observation of ttH production" for "… tt¯H …"), unless both
  differ. A lookalike with another identifier or page (a talk on the same
  result) no longer outvotes them as the work "the citation matches".
- A title cited with the work's own identifier and nothing else
  ("MoE-Mamba: … . arXiv:2401.04081") verifies, as the identifier alone
  does. The identifier now counts as a second field when everything else
  cited agrees; it was held at plausible ("gives too little to confirm
  it"). A title alone, a book's say, still can't verify.
- A title found in free text only as a word or two is no full match unless
  the authors, an identifier, the journal or the place say which work it
  is: "Iceland" of "Iceland: A Peaceful Secession" inside "The History of
  Iceland", or a one-word title ("13th"). Such a work was reported as the
  closest, a mismatch ("its authors differs"); now nothing is found.
- A title's opening words followed by "…" or "..." ("Scaling Rectified
  Flow Transformers… (Stable Diffusion 3)") partly match the work's title
  instead of differing from it.
- A book cited, its chapter's record found: a chapter whose book is the
  title cited, cited without "In:", editors or a page, is part of the
  work and no longer verifies as it ("The Priests" for "The
  Christianization of Iceland: Priests, Power, and Social Change"), so
  the book's own record ranks first.
- A bare ISBN-13 in a reference, without "ISBN" before it, is read as
  the book's ISBN: 13 digits, hyphens allowed, starting 978 or 979 and
  with a valid check digit, as models write them in a table's cell
  ("… | 15th (2020) | 978-1260452310"). ISBN-10s are still read only
  when labelled. `scan`'s mentions are unchanged: this is read only
  when a reference is read as a claim.
- An NBER working paper's number is read as its DOI
  (`10.3386/w<number>`) when NBER is named beside it ("NBER Working
  Paper w31113", "NBER Working Paper No. 16449", "NBER WP 9804"), and
  the reference gives no DOI. A wrong number then finds the other paper
  it names, instead of the cited title verifying alone (wild-4 #723).
- A journal's article cited as a working paper ("… NBER Working
  Paper.", without a number) is another version of the one cited:
  plausible, as for a preprint, not verified. A record whose venue is
  a working-paper series is still not read as a preprint server's.
- The title searched for a free-text reference no citation matcher
  found leaves out more of what isn't its title: a table row's other
  cells (its first cell is the title), a byline and year before it
  ("WHO (2003) Kangaroo Mother Care …"), a name written out before a
  comma ("Einar Arnórsson, Réttarsaga Alþingis (1945)"), a note in
  brackets ending it ("(Pearson)", "(2004, in Icelandic)"; one in
  capitals, such as "(MERS)" or "(JNC 8)", stays), a place and
  publisher ("Atlanta: Scholars Press, 1998"), and a series' volume
  ("Writings from the Ancient World 2") after the book's own title; a
  link ("https://doi.org/…") no longer outranks the title as a
  sentence. Open Library finds none of these books by the longer
  query.
- A model-written list's furniture is no longer read as a reference's
  title or authors: a label opening it, a trial's or a model's name
  before the byline ("DAPA-HF: McMurray JJV, …", "BaSICS (Finfer S et
  al. …", "Aktueller Überblick: S. Pirandola et al. …"), and commentary
  after the volume and page it cites, in its sentence or a later table
  cell ("… 39(11):2296-303 | Cluster RCT in Danish players. …"). Such a
  reference at the work's place, with its authors, was plausible for a
  title it never gave; it is verified.
- A journal's series letter is no author's initial: "Physics Letters
  B", "Physical Review D" or "Journal of Materials Chemistry A" in a
  reference no longer reads as a family name and an initial, naming
  someone the record lacks; nor is a model's "Title:" field label a
  name.
- A record's title is compared without the markup and furniture a
  provider writes into it, where the citation doesn't give them too:
  tags (`<em>…</em>`), math markup (`$$\sqrt{s}=13\,\text {Te}\text
  {V} $$`) and an overbar ("tt¯H") read as the letters they mark; an
  edition (", 14th Edition"), a code in brackets ("(MPB-35)"), a
  library's statement of who wrote it ("/ Elaine N. Marieb, Katja
  Hoehn") and a book's series in brackets ("(Verso Classics, 10)") are
  left out. Such books and papers were found but only partly matched, or
  lost to another work (wild-4 #319, #343, #367, #369, #455, #540, #543,
  #804; wild-3 #761).
- Journals told in more of the ways they're named: OpenAlex's name
  doubled over a slash ("Physical review. D/Physical review. D.") is
  read as each of its names, so "PRD" is Physical Review D; one word
  cited that is the initials of a run of the journal's words ("PRD" of
  "Physical Review D: Particles, Fields, …") is no other journal; an
  acronym of four letters or more written with each word's first letter
  or two ("TREE" for Trends in Ecology & Evolution) is the journal; "AER:
  Papers & Proceedings" at the American Economic Review's own volume and
  page is that journal; and OpenAlex's name for ACL's proceedings
  ("Proceedings of the conference - Association for Computational
  Linguistics. Meeting") is ACL's (wild-4 #377, #382, #469, #485, #595,
  #748; wild-2 #790).
- A book's own title, as its reference's shape suggests, is searched
  beside a citation matcher's hit that shares only a fragment of it (a
  one-word review titled "Wilding", for "Wilding: The return of nature
  to a British farm"), when that hit is the only pointer and the
  reference has no identifier or volume and page to look it up by: one
  more title search for such references. A hit sharing exactly that
  title is searched first, though it came third behind hits sharing it
  and more (wild-4 #574).
- A DOI whose registry (Crossref) contradicts OpenAlex's record of it on
  two of date, volume and page now gets the registry's record (#183).
  OpenAlex sometimes merges two works into one: it has two corrections to
  one guideline, 10.1111/1471-0528.18258 and 10.1111/1471-0528.70298, as
  one work, with the second's DOI and the first's date, volume, page and
  PDF. `lookup --full` of the second now serves Crossref's record (2026,
  133, 1823), with none of the merged record's other identifiers, PDF or
  abstract, and still lists the `disagreements`. A lookup of the first no
  longer carries the second's DOI, nor PMIDs and PMCIDs the registry
  doesn't confirm. `verify` no longer merges such a record with the
  registry's: a citation of the 2026 correction verifies as 2026, not
  2025. Records that differ on one field only (an online-first year, an
  article number for a page) and other providers' records merge as
  before.
- A plain `lookup` (without `--full`) now does the same for a record that
  looks like two works merged into one, so `aspero lookup
  10.1111/1471-0528.70298` serves Crossref's record too (#183). OpenAlex's
  record looks merged when its locations name two PubMed records, or
  another DOI of the same publisher's, or when it was found by a DOI that
  isn't its own. A preprint's or a dataset's DOI beside the article's,
  and one DOI spelled two ways, don't count. Such a lookup costs one
  Crossref request more, and lists the `disagreements` it finds. About 2%
  of OpenAlex's DOI lookups look merged; the rest ask Crossref nothing, as
  before.

## 0.38.3

Fixed:

- A panic (index out of bounds) verifying free text whose cited title
  had only joining words before it ("The Deep learning. Nature. …"):
  looking back for a main title before it reached the first word. In
  0.38.0 to 0.38.2; one such claim stopped a whole `aspero verify`
  batch, and failed an embedder's call.

## 0.38.2

Added:

- An author's OpenAlex id (#174, an embedder's ask): `Person.openalex_id`
  ("A5001226970"), from OpenAlex's records, and carried onto the same
  author in another source's record of the same version (a shared DOI or
  PMID) when family name and first initial agree, so a Crossref-led work
  names it too. It is what an `authorId` search takes, for an author's
  works without an ORCID. The JSON gives it as `openalex_id`, after
  `orcid`. In Swift, `Author` gains `openalexId: String?`, last,
  defaulting to `nil`, so existing calls still compile. Works saved
  before this have none until fetched again.

## 0.38.1

Fixed:

- A short free-text title beside other authors, at the place of another
  work in the same journal and volume ("LeCun Y, Bengio Y, Hinton G. Deep
  learning. Nature. 2015;521…" against Littman's paper in Nature 521),
  graded that work's title `unknown`, as if the reference gave none; it
  is `mismatch` (#172). Beside the work's own authors a short label
  ("RESP score") is still no other title.

## 0.38.0

Added:

- The pages as written (#169, an embedder's ask): `Claim.pages` (the
  range, "762-774", or a page), beside `page`, the first page. The
  claim as read takes it from free text and BibTeX, in every style the
  first page is read from; the JSON's `read.pages`. Given without
  `page`, its first page counts as the page. In Swift, `Claim` gains
  `pages: String?`, last, defaulting to `nil`, so existing calls still
  compile.

Fixed:

- A free-text title that is another work's title as its subtitle, after
  a main title of its own ("Assessment of Clinical Criteria for Sepsis:
  For the Third International Consensus …" for Singer et al.'s "The
  Third International …"), graded that work's title `match`; it is
  `partial`, as the same title given as a field is (#168).

## 0.37.1

Added:

- Free text's title and authors in the claim as read (#169):
  `Verification.read.title` and `read.authors` (and the JSON's
  `read.title`, `read.authors`), as the citation writes them, not as the
  record has them. Where a work was found, the stretch of text that
  matched its title and the names before it ("Seymour CW", "Liu VX", …,
  those before "et al." included); where none was, what the common
  layouts tell (Vancouver, APA, Harvard, Chicago, a quoted title). Left
  empty where it can't be told: a wrong title is worse than none. On the
  red-team corpora, the layout's title is the found one 99.8% of the
  times it answers, and answers for 78% of citations. Verdicts don't
  change.

## 0.37.0

Added:

- `compare(claim:works:)` on the handle (#166): scores works the app
  already has against a claim, offline, on `verify`'s terms for its own
  candidates. Each work gets its per-field `checks` and `confidence`, in
  the order given, so a search's results can be shown beside a citation
  field by field. The engine's `compare` does the same for Rust callers.
  A work is read from its full `json`, or from its fields when that can't
  be read.

## 0.36.0

Added:

- A verification's reason as stored data (#163), for an app that keeps
  verifications and words their reasons when it shows them.
  `Verification.reasonJson` is stable, versioned JSON (the JSON
  contract's `reason`, with `"v": 1`); `reasonFromJson` reads it back as
  the typed `Reason`, and `workFromJson` reads a work's full JSON
  (`Work.json`) back as a `Work`. A code or version a reader doesn't
  know gives `nil`, never an error, so a stored reason always loads.
- A difference of kind (a reply or correction cited as the work) names
  the work's kind in the JSON's `reason.differs[].kind`
  (`expression_of_concern`, `reply`, …).

## 0.35.0

Changed (breaking):

- One name for a notice, and "note" kept free for what people write about
  a work (#160). A retraction, correction or newer version is a
  **notice** everywhere; a bibliography entry's malformed field is a
  **field problem**.
  - CLI JSON and MCP results: a work's `updates` is `notices`, and its
    `update_to` is `notice_for` (as the FFI already called them). A
    `check` finding of kind `updated` is kind `notice`, its detail under
    `notice` (was `update`). A verdict's English reason says
    `notice: RETRACTED …` (was `note:`).
  - FFI: `Verification.notes` is `notices`; `BibNote` is
    `BibFieldProblem`, and `BibEntry.notes` is `problems` (`BibProblem`
    stays). No new enum cases.
  - Rust: core's `Update`, `UpdateKind` and `UpdateTo` are `Notice`,
    `NoticeKind` and `NoticeFor`; `Work.updates` and `Work.update_to` are
    `notices` and `notice_for`; the engine's `Verification.notes` is
    `notices`, and `Finding::Updated { update }` is
    `Finding::Notice { notice }`. aspero-bib's `Note` is `FieldProblem`,
    `BibEntry.notes` is `problems`, and `Finding::Entry { note }` is
    `Finding::Entry { problem }`.
  - The cache is unchanged: it stores a work's notices under their old
    names, so caches read the same in versions before and after.

Added:

- Diagnostics: a `request` with `status=cancelled` says why, last (#156;
  DESIGN "Diagnostics events"): `why=deadline` (its attempt's deadline
  passed), `why=done` (its call no longer needed it: a verify found its
  verdict while other searches were still out) or `why=caller` (its
  caller stopped waiting). An embedder tuning deadlines can now tell an
  early verdict's cancels from a deadline's.

Changed:

- MCP: the tool list is about 38% smaller (#157): from ~46,000 to
  ~28,400 characters (about 11,500 to 7,100 tokens) at 0.34.0's seven
  tools, which every session pays for before its first call. The same
  tools, arguments and results; only how the schemas describe them:
  - a work, the session's spend and a call's usage are each an object
    whose description names its keys, rather than every key spelled
    out as a property, in each tool that returns one; a second copy
    (`latest`, `candidates`) points at the first;
  - `search_supports`' `query` points at `search`'s query tree rather
    than repeating its schema;
  - the query tree says what `phrase` means once, not on each term;
  - `sort` is a plain enum; input schemas drop `$schema` (2020-12 is
    MCP's default) and Rust's integer formats and int16 bounds.

  A test caps the list's size, so it doesn't grow back unnoticed.

## 0.34.0

Added:

- An id per engine call on its diagnostics events (#152; DESIGN
  "Diagnostics events"): `call=<id>`, last, on the `call` event, on
  each `request` made for it (cache answers, replays and paid requests
  finished detached included), on `retry`, and on the debug companions
  `request_url` and `call_input`. Ids are unique within the process,
  from one counter. Each claim's call in a `verify_batch` of more than
  one claim, and its prefetch, has an id of its own and `parent=<id>`,
  the batch's, so a batch reads as a tree; a check's verifies are still
  its parts, their requests carrying the check's id. The MCP `tool`
  event says `call=` of the engine call the tool made (host tools make
  none).
- FFI: `CallToken.id()`, the id of the call the token is passed to: an
  embedder can log the same number beside its call. A verify of more
  than one claim gives it as each claim's call's `parent`.
- Rust: `CallId`, an id chosen before an engine call
  (`CallId::new().scope(work)`), which the calls made in its scope take.

Changed (breaking for embedders):

- MCP: host tools' scopes are declared by the host, not enumerated by
  aspero (#153). A scope is a string: `sources` is aspero's own, for the
  engine tools; every other names a host tool's scope as the host chose
  it (`history.read`, `history.remove`, `notes.write`), at most 64 ASCII
  letters, digits, `.`, `_` and `-`, never `sources`. A key may list and
  call a host tool only if it holds exactly that tool's scope; none
  implies another. A malformed scope on a key fails `start` (and leaves
  the key out of `setKeys`), on a tool fails `start` or
  `hostToolsChanged()`; a scope no tool declares grants nothing. Errors
  name the scope string ("it lacks the history.write scope").
- FFI: `McpScope` is gone. `McpKey.scopes` and `McpCaller.scopes` are
  `[String]`, and `HostTool.scope` a `String`. The old cases become
  `"sources"` and the app's own names: `.readHistory` →
  `"history.read"`, `.writeHistory` → `"history.write"`,
  `.removeHistory` → `"history.remove"`, for example, on the keys and
  the tools alike.
- FFI: `HostTool` declares its hints, which were derived from the scope:
  `readOnly` (default false), `destructive` (default true) and
  `idempotent` (default false), MCP's own defaults, listed as the tool's
  annotations; a read-only tool is never listed as destructive. The old
  annotations were: reading `readOnly: true, destructive: false,
  idempotent: true`; writing `readOnly: false, destructive: false`;
  removing `readOnly: false` (`destructive` left on).
- Rust: `aspero_mcp::Scope` is gone for `aspero_mcp::scope` (`SOURCES`,
  `check_host`, `check_key`); `http::Key::scopes`, `Caller::scopes` and
  `http::HostTool::scope` are strings, and `http::HostTool` gains
  `read_only`, `destructive` and `idempotent`.

## 0.33.0

Added:

- Diagnostics events (#146; DESIGN "Diagnostics events", a contract):
  a `request` per provider request as it completes (provider, op,
  status or failure kind, ms, time waited for pacing, attempt, cache
  `miss`/`replayed`, cost; `detached=true` for a paid request finished
  after its caller left), a `request` per answer served from the cache
  (`cache=hit` or `stale`), a `call` per engine call (op, items,
  patience, providers asked, ms, outcome or `cancelled`), a `tool` per
  MCP tool call, engine or host (tool, or `unknown` for a name no tool
  has, key name, outcome, ms, cost), and `retry`. Info-level events
  hold counts, codes and times only; what was asked (queries, titles,
  identifiers, URLs) is only in `debug` companions (`request_url`,
  `call_input`, `tool_input`).
- FFI: `enableSystemLog(subsystem:level:)` sends them to Apple's unified
  log under the embedder's subsystem, by category (`net.<provider>`,
  `cache`, `budget`, `engine`, `mcp`), at `LogLevel.info` or `.debug`;
  debug lines are logged private, redacted outside a debug session. It
  installs the process's global `tracing` subscriber, so it returns
  false when called again, after another subscriber, or off Apple
  platforms.
- `CitedField::Identifier` (FFI `CitedField.identifier`, JSON `"field":
  "identifier"`): a claimed identifier that isn't the work's, beside
  another that is, with the work's of its kind as `actual` and the one
  claimed as `cited` (#148). A new enum case for exhaustive switches.

Changed:

- CLI `-v` no longer shows each request's URL, only its provider, op,
  status and times: URLs (which carry queries and identifiers) moved to
  `-vv`. Log targets are now `aspero::net` (was `aspero::http`,
  `aspero::retry`, `aspero::decode`), `aspero::engine` (was
  `aspero::graph`), `aspero::cache`, `aspero::budget` and `aspero::mcp`;
  warnings and info events give errors by kind, their text at debug. The
  default (no `-v`) now shows the network's warnings too: shared pacing
  failing, paid calls still finishing at exit.

Fixed:

- `--split` reads a tagged record as a reference of its own: a line
  starting a `{{cite …}}` template, an RIS record (`TY  -`) or an
  EndNote one (`%0`) starts a reference, and a template with its braces
  closed or an RIS record at `ER  -` ends one (#141). A template and a
  one-line RIS record pasted together were one reference, blending two
  works; RIS records written a tag per line, one after another, were
  one too.

Fixed (red team round 7, #148, from `bench/redteam/wild-3.jsonl`;
measured offline on round 6's tape: wild-3's wrong citations verified
fell from 25 of 122 to 8, and no correct citation of holdout-5, wild-2,
holdout-6 or wild-3 changed its verdict):

- Wrong citations `verify` verified, now plausible:
  - A work's DOI beside a PMID or PMCID that isn't the work's (another
    paper's, a few digits off: 17 of wild-3's 25): its identifiers partly
    agree, and the reason names the identifier. Not a mismatch, since a
    record's own PMID is sometimes wrong; a record without a PMID
    contradicts none, and one any source of the work gives agrees. DOIs
    and arXiv IDs aren't held to the work's this way (a work may have
    several).
  - Two claimed identifiers whose records are two works (the work's PMID
    beside another paper's DOI), unless the two records are one work's.
    Identifiers that all name another work are a mismatch, as before.
- A bare PMID standing as a Markdown table's cell beside a DOI ("… |
  10.1001/jamacardio.2016.0695 | 27438392 (verify)") is that PMID: the
  only cell of 7 or 8 digits, alone or with a bracketed note. Bare
  numbers in prose, in a row without a DOI or inside a cell are still
  none.

## 0.32.0

Added:

- MCP: a fourth scope, `RemoveHistory` (`remove_history`; FFI
  `McpScope.removeHistory`), for host tools that remove, untag or delete
  (#144). Checked like the others and not implied by `WriteHistory`, so
  a key may add without being able to remove; its tools are listed as
  destructive, and a key gaining or losing it hears `tools/list_changed`.

Fixed:

- A paid OpenAlex request already sent is finished and counted when its
  caller stops waiting (#139). A claim verified while its other searches
  were still out cancelled them mid-flight: OpenAlex charged for them,
  but their cost was missing from the usage, the credit spent here and
  the caps, and their answers from the cache and the tape (29% of a live
  run's OpenAlex requests; the balance fell 1.37× the costs counted).
  They now finish in the background, counted and cached as an awaited
  request is. Requests still waiting for a pacing slot are cancelled, as
  before, so the early stop still saves them. New `Engine::settle`
  waits, with a bound, for those finishing; the CLI waits up to 10 s
  before it exits, and `verify` and `check` add their usage to what they
  report.
- `verify` no longer panics on a reference holding a character that folds
  to two words, such as "½" ("1⁄2"): their spans overlapped, and reading
  the text between them sliced backwards.

Fixed (red team round 6, #126, from `bench/redteam/holdout-5.jsonl` and
`wild-2.jsonl`; measured offline on 0.31.0's tape: holdout-5's wrong
citations verified fell from 36 of 613 to 13; wild-2's correct citations
missed from 52 of 910 to 6, the rest of the change waiting on requests
the tape lacks):

- Correct citations `verify` missed:
  - A model-written reference whose only identifier is a bare arXiv
    number after a colon, as a table's cell or last ("Chan et al.,
    NegotiationToM: 2404.13627", "… | 1706.03741 | NeurIPS 2017") cites
    that arXiv ID. `scan` still reads bare numbers in prose as none.
  - An arXiv number's year and month ("1811.07871") is no cited year.
  - Titles' acronyms of their own words ("LLMs", "RLHF", "ToM") read as
    the words; a title's acronym ("Advanced RAG") is no byline.
  - Books: the title a reference cites is searched, not a matcher hit's
    run of a publisher's words sharing one of its words ("Ethiopian
    Public Health Association"), nor only a book review's title holding
    the whole citation; titles are read after bylines written "Family,
    Given," ("Vidal-Naquet, Pierre, La torture dans la République,
    Paris, Minuit, 1972") and after Harvard's "(2011)" without a stop.
  - An article found only reprinted later as a chapter of a collection,
    cited with its original year, is another version: plausible, not a
    mismatch.
  - A reference giving authors, year, journal and a bare DOI but no title
    is untitled: its DOI's words are no title.
  - A journal named with a volume and page counts though the title holds
    its word ("Physiotherapy, 40(8)").
- Wrong citations `verify` verified, now plausible:
  - Another meeting of the same society: an acronym fits a meeting's name
    only through two words or more and its furniture's initials ("MM" is
    not the Conference on Multimedia Retrieval), an acronym alone that a
    known conference can't make is another ("WWW '18" for CIKM), two
    acronyms that differ are two meetings, and a conference paper's
    container is its meeting's whatever its name. BibTeX's `booktitle`
    cites proceedings.
  - A title only partly the record's, words missing that aren't
    misspellings, unless the claimed identifier or the place agrees (a
    journal version's title cited for its preprint); a word replaced after
    the record's main title ("The Male Quixote").
  - Invented co-authors beside bylines in capitals ("JOHN R. JAENIKE") or
    of family names alone; names given for a record without a byline.
  - A journal's article cited as a chapter of an edited book named as its
    journal, its volume not cited; a conference paper cited at a volume
    and issue.
  - A supplement's roman page ("2009;18:ii5-ii8") is read with its volume.
  - IEEE's "Notice of Retraction:" is a marker, as "RETRACTED:" is.

## 0.31.0

Added:

- `Budget.creditSpentTodayHereUsd` (FFI, defaulted `nil`), JSON
  `credit_spent_today_here_usd` and a "$0.0100 here" figure in `aspero
  budget`: the prepaid credit charged today to calls made through aspero
  sharing this cache file, beside the key-wide `prepaidSpentTodayUsd`
  (#136). Engine: `Budget::credit_spent_today_here`.

Changed:

- The credit cap (`--openalex-credit-cap-usd`,
  `Config.openalexDailyCreditCapUsd`) counts the credit spent here, not
  everything on the key (#136): OpenAlex gives one key per account, so a
  researcher's scripts spending credit no longer stop aspero. Each paid
  call's cost counts once its response says the allowance is gone (the
  call that used it up, only the part past what was left), kept per day
  in the cache file (`credit_here`), shared by every process using it.
  The stop says "($0.26 of credit spent today through aspero here)", and
  `BudgetCap.spentUsd` for `.credit` is that figure; `spendableTodayUsd`
  counts credit left as the cap less it. The allowance cap still counts
  the whole key. A stop at the credit cap no longer asks `/rate-limit`
  first, since stale header balances no longer decide it. Library:
  `PrepaidDays` gains `add_credit_here` and `credit_here`.
- The FFI crate's records and the `Aspero` handle's methods are split into
  modules by domain. No Swift API changes, but 31 binding checksums do
  (uniffi hashes each item's module path): regenerate the Swift bindings
  with the library, as the xcframework does.

## 0.30.0

Changed:

- Developer: under the HTTP tape, identifiers are looked up one per
  request (`EngineBuilder::taped`, set by `StandardConfig::http_tape`), so
  each ID's answer, found or not, is a tape entry of its own and replays
  however later batches are made up (a code change moving which claims
  carry identifiers no longer turns every later batch into a miss). A
  batch an older tape holds whole still replays. Verdicts are the same;
  recording costs no more (OpenAlex's single-work lookups are free, its
  batch filters $0.0001 each) but sends more requests (DESIGN "HTTP
  tape").

Fixed (from a held-out red team 0.27.0's fixes never saw,
`bench/redteam/holdout-1.jsonl`: wrong citations verified fell from 29
of 351 to none, 229 of them answered, the rest at OpenAlex's daily cap;
real ones verified 351 of 382, from 343, and accepted 375, from 373):

- The journal is read in more styles: Nature's single page after a
  dotted name ("J. Org. Chem. 101, 6301 (1994)"), IEEE's comma after one
  ("Mach. Intell., vol. 56"), Chicago's issue and bracketed year
  ("Journal 94, no. 2 (2004): 317-321", which read the issue as the
  volume, and "“…” eClinicalMedicine (2010)."), a colon inside a name
  ("JAMA: The Journal of …"), the words after a quoted title in sentence
  case ("Revue historique"), and dotted names after a title in title
  case ("… by Nanoparticles. J. Am. Chem. Soc."), where each reading is
  weighed and the journal is clearly another only if every one is.
- A record in a journal whose type isn't given (Europe PMC's) is held to
  its journal like an article, structured claims included.
- A year or journal word inside a DOI or link ("10.1113/jphysiol.1974…",
  "10.1093/brain/…") is not the year or journal cited.
- A byline naming people as IEEE, MLA or BibTeX write them, none of them
  the work's authors, makes the authors different, not unknown; a
  co-author with initials of their own is no given name of the next.
- A BibTeX entry's title is compared as its title (not a booktitle that
  is a proceedings' name), and a quoted title counts however short.
- A book doesn't confirm a BibTeX `@article`'s journal; the original
  isn't verified for a correction of it cited ("Corrigendum to “…”"); a
  record without its page takes it from another record of the work in
  the same journal and volume.
- A title in capitals ("… WOMEN ON ORAL CONTRACEPTIVES …") no longer
  reads as names.

Fixed (from a second held-out red team, `bench/redteam/holdout-2.jsonl`,
replayed offline from the tape of round 2's run: wrong citations verified
fell from 39 of 399 to 2, 87 claims needing requests the tape lacks; real
ones mismatched or not found fell from 19 to 9 of 441):

- A conference paper cited at another conference (CVPR's at ICCV, KDD's
  at ICML) is plausible, the venue named: the major conferences are told
  by acronym or name, the record's by its proceedings or IEEE DOI. A
  preprint server's copy cited in a conference's proceedings can't
  confirm the conference: plausible, as a copy can't confirm a journal.
  Real NeurIPS or ICML citations whose only record is arXiv's are
  plausible too.
- A title with words swapped for others anywhere in it, several
  together ("Likelihood Determinants" for "Risk Factors", "A Controlled
  Study" for "A Randomized Trial"), in free text or a structured claim,
  is plausible at most; spelling, abbreviations, numbers spelt out and
  words broken at a line's end still match.
- More locators and journals are read: MLA's `77.4 (2005): 1321-1373`,
  Harvard's `pp.58-63` and `p.054433`, IEEE's `Art. no. 615`, prose's "the
  2007 … paper in Psychol Sci (…)", and dotted names after a title in
  title case ending in a short abbreviation (`… Creation. Psychol. Sci.
  5, 14`), each reading weighed.
- Invented co-authors beside a real first author are caught where the
  record gives a family name in capitals (`Seok-Bae LEE`), and next to
  Vancouver initials (`Rangel TR, Thalubrecht HL, …`).
- A journal word inside the work's title isn't the journal cited
  (`… monitoring autophagy. bioRxiv [Preprint]`), and a record OpenAlex
  types a preprint but in a journal PubMed indexes is that journal's
  article, so either cited as a preprint is plausible.
- A Chinese or Japanese title is a title given, however few spaces: one
  at another work's journal, volume and page is no longer verified.
- A BibTeX entry's arXiv `eprint` and `pmid` are identifiers claimed, so
  an unassigned arXiv ID there is checked.
- A record a provider gives for an identifier it doesn't list (OpenAlex
  answers a Zenodo version's DOI with the concept's record) carries it:
  the version's DOI no longer "does not exist".
- An inverted name in a record (`Lubrano, Emanuele`, DataCite's) is split
  as one; a claimed double-barrelled name an author's record shortens
  (`Hirschi-Santelmo` for Hirschi) and an organisation among a structured
  claim's authors are no strangers; BMJ's page `698.1` is page 698.

Fixed (from a third held-out red team, `bench/redteam/holdout-3.jsonl`,
replayed offline: wrong citations verified fell from 36 of 426 to none;
real ones verified 474 of 508, from 475, and accepted 490):

- A paper cited in any other meeting's proceedings is plausible, the
  venue named: proceedings' names are compared by what they are about,
  their furniture (Proceedings of the, ordinals, years, Annual,
  International, ACM/IEEE, SIG…, Conference on) set aside, and by their
  acronyms ("In … Conference on Computers and Accessibility (ASSETS
  '15)" for an HRI paper). A journal's article cited "In Proceedings of
  …" a meeting is another venue too. A record giving its pages but not
  its proceedings (OpenAlex's of ACM papers) takes them from another
  record of the same DOI, so the venue is checked whichever is kept.
- A book's chapter cited as a journal's article (a volume and issue, its
  book's title or a journal as the journal) is plausible, its volume
  named; nor does the book verify for it.
- An RIS or EndNote record or a citation template sent as a JSON claim's
  `text` keeps the fields it gives: an RIS record on several lines kept
  only its DOI (and verified by it whatever authors it named), or was
  refused as empty without one.
- A work named by its claimed identifier, whole title and place, cited
  with other authors, is plausible rather than a mismatch.
- A journal's words in a reworded title before it are the title's, not
  the journal's, so the title is compared; an invented co-author among
  names in a script without capitals (Arabic) is seen; a volume
  numbered like a year (`2007.0(52)`) is no year cited; prose naming a
  journal before its volume and pages (`showed in Cancer Epidemiology,
  38, 211–214`) is read; "Research Square" names a preprint server.
- Developer: OpenAlex's 404s answered on prepaid credit, past the daily
  allowance, are recorded on the HTTP tape (they read as a spent budget,
  so a red-team run on credit replayed its "not found" lookups as
  misses). The red team counts an ISBN-10 or a versioned DOI as the
  work's own identifier.

Fixed (from a fourth held-out red team, `bench/redteam/holdout-4.jsonl`,
and 394 references two language models wrote, `bench/redteam/wild-1.jsonl`,
replayed offline: wrong citations verified fell from 74 of 481 to 9, and
in wild-1 from 4 of 31 to 3; real ones verified 537 of 569, unchanged,
and in wild-1 309 of 363, from 305):

- A sister journal cited is another journal, plausible with the journal
  named: the family's parent for a sister's article ("JAMA" for JAMA
  Oncology, "The Lancet" for The Lancet Infectious Diseases, "Nature"
  for Nature Medicine) or a sister for the parent's ("JAMA Intern Med",
  "NEJM Evid", "JACC Heart Fail"). One name inside the other no longer
  makes them possibly the same; what each has of its own decides, an
  acronym's expansion, a series letter, a place, edition or descriptive
  subtitle aside. Abbreviations still match ("Lancet Infect Dis").
- A meeting of the same society cited is another venue: a society's
  acronym before its other meetings ("International AAAI Conference on
  Web and Social Media") isn't its conference's, and a venue cited by an
  acronym the record's name can't make (ICECS for the Midwest Symposium
  on Circuits and Systems) is another meeting. A copy in no venue (a
  repository's, a talk's) can't confirm a meeting cited.
- A journal's article cited by its preprint's DOI (Research Square,
  Preprints.org, bioRxiv, SSRN, …) with the journal's name and place is
  plausible, the server named; so is a preprint's record, its server DOI
  claimed, cited in a journal by name alone. An arXiv identifier beside
  a journal or venue still verifies.
- A journal's article cited as a chapter of an edited book ("In: …,
  editors. Handbook of …") is plausible, another container.
- A correction notice titled "Author Correction:" or "Publisher
  Correction:", typed a correction by its record, or titled "… –
  RETRACTION", is not the original it corrects; a claim citing one after
  its year ("(2015) 'Correction: …'") cites one.
- As models write them: a trial's label before the byline
  ("EMPEROR-Reduced (…): Packer M, …") is no invented author; BibTeX's
  accents (`Veli{\v{c}}kovi{\'c}`) are read; a record's garbled dash
  ("205???210") or title running on into a second sentence no longer
  differs; a page with a section's letter (`pp. R3–R20`, BMJ's `m1123`)
  is read; a journal's letters numbered in its volumes are the journal.
- A reference's own title (BibTeX's, a quoted one) is searched when the
  citation matchers' hits share only part of it, or only other words
  (a publisher's), with the reference.
- Developer: the red team compares identifiers however a corpus writes
  them (bare DOIs, `PMID:`), and prints a criterion with nothing to
  measure as n/a.

## 0.29.0

Added:

- Pages that aren't scholarly works (#119): `claimFromPage` tells a
  scholarly work's page (an identifier, citation tags, scholarly JSON-LD,
  a publisher's site, or no markup to tell) from a web page (a Wikipedia
  article, a news story, guidance), and a web page has no claim to
  verify. `PageClaim.kind` (`PageKind`: `work`, `webPage`) and
  `PageClaim.webPage` (`WebPage`: title, site, canonical address
  normalised, people as authors, published, updated, language, and its
  key, `url:` and the address), read for every page with a title.
  `webPageWork(page, accessed)` makes it a `Work` of type `webpage` that
  `export` writes as BibTeX `@misc` (`howpublished`, `note` with the
  site and access date), RIS `ELEC` (`Y2`, `LA`) and CSL-JSON `webpage`
  (`accessed`, `language`: a Zotero Web Page), and `cite` formats in any
  style. `Work.accessed` and `Work.language`; core `WorkType::WebPage`,
  `Work::accessed`, `Work::language`, `webpage::{PageKind, WebPage,
  normalise_url}`. `aspero verify --html FILE --url URL` shows a web
  page's record (exit 0) rather than verifying it, and writes it out
  with `--format bibtex|ris|csl-json|cite`, read on `--accessed DATE`
  (today by default).

Fixed:

- `claimFromPage` titled a page by its JSON-LD `headline` before its
  `name` (#118): Wikipedia's `headline` is the article's short
  description ("American actor and novelist (1930–2025)"). `name` comes
  first now, unless it isn't a title. A page title's suffix also goes
  when it is the name the page gives its own site (`og:site_name`,
  JSON-LD's website or publisher), even one holding a separator.
- A page's values lost anything that looked like a tag once decoded, so
  a title naming one ("&lt;meta&gt;: The metadata element") lost it. Only
  formatting markup (`<i>`, `<sub>`, `<span>`, JATS's, namespaced tags)
  is taken out now, escaped or not.

## 0.28.2

Added:

- `Budget.spendableTodayUsd`: what this engine's paid calls may still
  spend today under both caps, as `aspero budget` counts it
  (`Engine::spendable_today`), and `Budget.creditCapUsd`, the credit cap
  in force ($0.25 when unset), so callers needn't repeat the policy.

## 0.28.1

Added:

- Each MCP key's spend today (#113): `HttpServer::status` gains
  `KeyStatus.spent_today_usd`, `Status.spend_day` and `spend_resets_at`
  (FFI `McpKeyStatus.spentTodayUsd`, `McpStatus.spendDay`,
  `spendResetsAt`): the ledger's figure for the UTC day plus spend not yet
  recorded, the same the key's daily budget is checked against.
- What OpenAlex charges (#113), from `/rate-limit`'s `endpoint_costs_usd`
  (so with a key): `Usage.prices` and `Budget::prices` (a `Prices` of
  `singleton`, `list`, `search`, …), `Budget::search_price`; FFI
  `Budget.searchPriceUsd` and `Budget.prices` (`[BudgetPrice { endpoint,
  usd }]`). `Engine::spendable_today`: what paid calls may still spend
  today under the caps (the allowance left to its cap, then credit to the
  credit cap). `aspero budget` adds "searches $0.001 each, about 850 left
  today" (spendable over the search price, rounded down) and JSON
  `spendable_today_usd`, `search_price_usd`, `searches_left_today`,
  `prices_usd`.

## 0.28.0

Added:

- References pasted as a Wikipedia citation template (`{{cite journal
  |last1=… |title=… |journal=… |doi=…}}`, any `cite …` or `citation`), an
  RIS record (its lines run together on one, or not) or an EndNote record
  (`%0 Journal Article %A … %T …`) are read as their fields, a structured
  claim, wherever a reference is taken (`verify`'s arguments and stdin,
  MCP, the apps). A stdin line starting with `{{` was refused as invalid
  JSON; one starting with `{` that isn't meant as JSON is a reference
  now too.
- Developer: an HTTP record/replay tape (`ASPERO_HTTP_TAPE`,
  `ASPERO_HTTP_TAPE_MODE=replay-only`), on by default for `verify_bench`
  and `scripts/redteam.py`: each distinct request is paid for once and
  replayed free after, offline if asked (DESIGN "HTTP tape").
- A daily cap on OpenAlex prepaid credit (#110), beside the allowance's:
  `openalex_daily_credit_cap_usd` (engine `StandardConfig`,
  `EngineBuilder::daily_credit_cap`; FFI `Config.openalexDailyCreditCapUsd`,
  nil for the default; CLI `--openalex-credit-cap-usd` /
  `ASPERO_OPENALEX_CREDIT_CAP_USD`). Once the free allowance is all used
  (by anything using the key), paid calls go on, spending credit, while
  the credit spent today is under it; until then the allowance cap holds
  the rest of the allowance back. 0 never spends credit (DESIGN
  "Resilience").
- Which cap stopped a call: `Error::BudgetCapped` gains `which`
  (`CapKind::Allowance` or `Credit`), FFI `BudgetCap.capKind`
  (`BudgetCapKind.allowance` / `.credit`), with `capUsd`/`spentUsd` the
  cap reached and what's spent against it; a credit stop reads "stopped at
  today's credit cap of $1.00 ($1.02 of credit spent today)".
- Credit spent today and the credit's expiry on `Budget`:
  `prepaid_spent_today` / `prepaid_expires_at` (FFI
  `prepaidSpentTodayUsd`, `prepaidExpiresAt`; `aspero budget` JSON
  `prepaid_spent_today_usd`, `prepaid_expires_at`, and `allowance_cap_usd`,
  `credit_cap_usd`). OpenAlex doesn't report the spend: it's the day's
  first balance seen, kept in the cache file so every process and restart
  agrees, less the balance now, a top-up raising the start; a day first
  seen part-way through undercounts. `Usage.prepaid_expires_at` from
  `/rate-limit`, read as JavaScript prints a date (or ISO).

Changed:

- OpenAlex prepaid credit is now capped at $0.25 a day by default
  (before, it was spent freely once the allowance was gone, unless an
  allowance cap at or under the allowance stopped every paid call). Set
  `--openalex-credit-cap-usd` (or the config field) to allow more, or 0 to
  spend none. With a key, the first paid call of a process now asks
  `/rate-limit` (free) first, as an allowance cap already did. The
  benchmark and `scripts/redteam.py` set their own credit cap, $5.
- `aspero budget` says both caps in their terms: "free allowance $0.0498
  of $1.00 used today (cap $0.50), resets 00:00 UTC; credit $0.0300 spent
  today (cap $0.25), $4.97 left, expires 2027-02-14".

Fixed:

- Credit spent today no longer runs far past the truth ("$5.33 of credit
  spent today" for $0.34 spent): OpenAlex's servers answer with balances
  up to $0.30 apart, the stale ones higher, and each rise was taken for a
  top-up. A response's balance now only ever lowers today's figure; only
  `/rate-limit` (which says the credit bought) sets it either way or tells
  a top-up; and a stop at the credit cap is checked with a free
  `/rate-limit` first (at most once a minute). `Budget.prepaid_remaining`
  is that balance, not the last response's. The first `prepaid_day`
  table is dropped. `Usage.prepaid_bought` (OpenAlex
  `prepaid_balance_usd`).
- OpenAlex is no longer stopped until the reset ("usage quota
  exhausted") by a failing call (a per-second 429, a server fault) made
  once the day's allowance is used up while prepaid credit is left:
  OpenAlex spends the credit then, so only no credit left either (or its
  `not_enough_credits`) is a spent budget.

## 0.27.0

Added:

- `docs/accuracy.md`: what `verify` promises (a fabricated or miscited
  reference shouldn't come back verified; plausible is "check it") and
  what it can't check, the verdict policy, the red-team method (held-out
  and adversarial rounds), acceptance criteria and the release gate, the
  0.26.0 baseline, and how to reproduce it. Linked from the README and
  DESIGN.
- Issue forms: "Wrong verdict" (the citation, the verdict, the JSON
  output, the right work, the version and where it ran), "Bug" and
  "Feature"; `scripts/issue-to-case.py <n>` turns a wrong-verdict issue
  into a red-team case in `bench/redteam/reports.jsonl`.
- `verify --report`: after each result, a link to a new wrong-verdict
  issue with the form filled in (JSON: `report_url`), the output
  shortened to keep the link under 7,000 characters. Nothing is sent: the
  link is only printed.

Fixed (from the red team of #102: wrong citations verified fell from 31
of 152 to none, with real ones accepted 152 of 155, from 147):

- A citation naming co-authors a work doesn't have is no longer
  verified on its first author: it's plausible, its authors to check.
  Not for consortia, bylines cut short, or books.
- A title with words added ("Deep learning for medical image analysis"
  for "Deep learning"), a subtitle the work lacks or another one, or a
  word replaced ("Hydroxychloroquine in …" for "Dexamethasone in …") or
  words inserted ("… Septic Shock in Adults and Children (Sepsis-3)") is
  plausible at most. A dropped subtitle still matches, as does a subtitle
  added to a book's title (book records often leave it out).
- A year inside a title ("Cancer statistics, 2020") no longer stands in
  for the year cited, and is part of the title: the 2020 report cited as
  of 2018 with its volume and pages is plausible, the year named, not the
  2018 report nor "Colorectal cancer statistics, 2020". "CA Cancer J
  Clin" now matches "CA: A Cancer Journal for Clinicians".
- The cited journal is read in more styles: before the year ending a
  Vancouver reference ("… JAMA. 2020."), before its DOI link, IEEE's
  "vol." and "no.", Harvard's "'…', Chest." and "pp.", BibTeX's
  fields, prose ("… reported in Gastroenterology (1984)"), after a title
  ending in a capitalised word ("… Wuhan, China. Lancet."). A wrong journal there, alone or with the year one off, is
  plausible, not verified.
- Nature's single page ("Nature 530, 484 (2016)"), Harvard's pages and
  BibTeX's volume and pages are read, so wrong ones are caught.
- Another work's title at a work's journal, volume and page is a
  different title, not a missing one: plausible at most, never verified.
- A copy without journal, volume or page (a Zenodo deposit, a report)
  no longer verifies a citation of the journal article, nor outranks it.
- A preprint cited in a journal by name, and a journal article cited as
  a preprint, are other versions: plausible.
- Real works missed before are found or accepted: conference papers
  without DOIs (the title a reference suggests is searched when the
  citation matcher has none), a book found only reprinted in a reader,
  and a dataset whose DOI's record carries a later version's year.

## 0.26.1

Fixed (found by fuzzing, `fuzz/`):

- An `author_id` like an ORCID with extra hyphens (`0000-0002-18-5-0097`)
  panicked instead of being refused, in a query tree from the CLI, the
  MCP tools or the FFI.
- A .docx file inflating to gigabytes was read whole: parts are read up
  to 64 MB, a larger body unreadable.
- Each identifier kind's own parser (`WorkId::parse_as`, as a page's
  `citation_doi` is read) now cleans look-alikes (Unicode dashes,
  zero-width spaces) as `WorkId` parsing and `scan` do.
- A soft hyphen ending a DOI's line, the next not continuing it, is no
  longer read as a `-` ending the DOI.

## 0.26.0

Added:

- MCP activity as data beside its summary (#100): `http::Activity` and
  Swift's `McpActivity` have `error` (the kind, when it failed: Swift's
  new `McpErrorKind`, from `invalidArguments`, `notFound`, `forbidden`
  and `unsupported`, the agent's own doing, to `unavailable`,
  `throttled`, `auth` and the app's `timeout`, with `other` last for
  kinds added later), `errorMessage` (the whole message, without
  "error: "), `query` (what an engine tool was asked, as given: the
  keywords or the query tree in a line, `title:sepsis AND years:2018–`,
  identifiers or citations joined with "; ", at most 500 characters) and
  `count` (how many came back: works found, looked up, verified,
  references listed). An app tool's `query` and `count` are empty. The
  summary is as it was; the new fields default to `nil`, so Swift code
  building an `McpActivity` still compiles.

## 0.25.0

Added:

- A claim's site, the page it was read from (#98): `claimFromPage` and
  `verify --url` fill it from the address's host (`jamanetwork.com`),
  `site` in a JSON claim and `--site HOST` give it otherwise, and Swift's
  `Claim` has `site`. It's a hint of the publisher, never the journal nor
  a difference reported. For a claim without identifiers from a known
  publisher's site (JAMA Network, Oxford Academic, Nature, Elsevier's
  sites, Wiley, Springer and BMC, ACS and some 30 more, by registrable
  domain), Crossref is also asked for the title among the publisher's
  works (its DOI prefixes, free), and between candidates that match about
  as well the publisher's is chosen: a title shared from JAMA's page
  ("Treatment of Acute Ischemic Stroke: A Review") is now JAMA's review,
  not an older article of that title elsewhere. It never makes a match
  verified, never outranks a clearly better one, and with no candidate
  from the publisher changes nothing. When it decided, JSON says
  `chosen_by_site: true` and Swift's `Verification.chosenBySite`.

## 0.24.0

Added:

- A claim from a publisher's article page, for addresses that don't say
  which work they show (JAMA Network, Oxford Academic): `claimFromPage`
  (Swift) and `aspero verify --html FILE --url URL [--title TEXT]` read
  the page's markup, as a browser rendered it, offline: Highwire
  `citation_*` tags, PRISM, Dublin Core and schema.org JSON-LD, each field
  from the first that gives it, then `og:title` or `<title>` without the
  site's name (" | JAMA | JAMA Network"), then the title a browser gave it
  unless that's link text ("Full Text", "PDF"), and the address's
  identifiers. Every identifier found is claimed, so `verify` checks it,
  or `lookup` takes it. Without the markup, the address and the title
  alone. Swift's `PageClaim` holds the identifiers (`Mention`s), the
  `Claim` to verify and the `PageSource` that answered; JSON echoes
  `page_source`.

## 0.23.0

Added:

- Publishers' article addresses, pasted or dragged from a browser, are
  read as the work they show, by `scan` and so by `lookup`, `verify`,
  `identify`, MCP and the app: Nature's `nature.com/articles/…` pages as
  their DOI (`nature14539` is `10.1038/nature14539`), and ScienceDirect,
  Cell and The Lancet pages by Elsevier's PII, a new kind of identifier
  (`pii:S2772940026000032`). Crossref finds the DOI a PII belongs to (one
  free call), and the work is then looked up as that DOI, so results are
  the same as for the DOI. A PII Crossref doesn't know is not found.
- Each mention `scan` finds says whether it was read from a web address
  (`from_url` in JSON, only when it was; `fromUrl` in Swift), so the app
  can say a work was found from its address.

## 0.22.1

Changed (the CLI's tables and text; JSON and the other formats are as
they were):

- Tables fit the terminal: identifiers are never broken, titles get the
  width left, low-value columns drop or move under the title when narrow,
  and rows of several lines are ruled apart. Search tables no longer show
  the provider's raw score.
- Text wraps to the terminal with hanging indents (unwrapped when piped).
  Numbers have thousands separators, work types read in words ("journal
  article"), and `analyse` numbers its works from 1 and leads each line
  with the work.
- `verify` text gives the verdict, why (unless it simply matches) and each
  field's check as ✓/~/✗, without repeating the work; its table shows the
  work matched.
- `verify` and `resolve` with no citation read one per line from stdin
  when piped, as `lookup` does; on a terminal they say how to give one.
- Batch progress overwrites itself on stderr, only on a terminal. Colour
  is kept to verdicts and secondary lines; `NO_COLOR` turns it off.
- `lookup` says why an input wasn't looked up below the table.

## 0.22.0

Breaking: names now agree between Swift and JSON, and money says its
unit. Only names change; values and shapes stay as they were.

- Usage's cost: `cost` → `costUsd` (Swift), `cost` → `cost_usd` (JSON).
- Usage's remaining budget: `remaining` → `remainingUsd`, `remaining` →
  `remaining_usd`.
- Usage's daily allowance: `limit` → `limitUsd`, `limit` → `limit_usd`.
- Usage's prepaid balance: `prepaidRemaining` → `prepaidRemainingUsd`,
  `prepaid_remaining` → `prepaid_remaining_usd`.
- `Budget`'s fields in Swift: `remaining` → `remainingUsd`, `limit` →
  `limitUsd`, `prepaidRemaining` → `prepaidRemainingUsd`.
- `aspero budget`'s JSON: `limit` → `limit_usd`, `used` → `spent_usd`,
  `remaining` → `remaining_usd`, `prepaid_remaining` →
  `prepaid_remaining_usd`.
- A reached daily cap's figures: `BudgetCap.cap` → `capUsd`,
  `BudgetCap.used` → `spentUsd` (Swift only: JSON gives the cap as an
  error message).
- An analysis' estimate: `Estimate.usd` → `costUsd` (Swift), `usd` →
  `cost_usd` (JSON; Rust: `Estimate::cost_usd`).
- The OpenAlex daily cap: `Config.openalexDailyCap` →
  `openalexDailyCapUsd` (Swift), `StandardConfig::openalex_daily_cap` →
  `openalex_daily_cap_usd` (Rust), `--openalex-cap` → `--openalex-cap-usd`
  (the old flag still works) and `ASPERO_OPENALEX_CAP` →
  `ASPERO_OPENALEX_CAP_USD` (the old variable is still read when the new
  one isn't set).
- A search's cursor for the next page: `SearchResults.next` →
  `nextCursor` (JSON already `next_cursor`).
- How a result was served: `SearchResults.freshness` and
  `Lookup.freshness` → `served` (JSON already `served`; the enum is still
  `Freshness`).
- A lookup attempt's failure: `Attempt.message` → `error` (JSON already
  `error`).
- A work's deduplicating identifier: `Work.canonical` → `canonicalId`,
  `canonical` → `canonical_id`.
- A DOI found only with its trailing punctuation kept:
  `Lookup.withPunctuation` → `foundWithTrailingPunctuation`; JSON's
  `"note"` → `"found_with_trailing_punctuation": true` (Rust:
  `Looked::found_with_trailing_punctuation`).
- The work a verdict is about: `Verification.best` → `bestMatch`, `match`
  → `best_match` (a `check` entry's `match` too; Rust:
  `Verification::best_match`).
- Providers that failed: `Verification.failures` → `errors` (JSON already
  `errors`).
- The caller's key, echoed: `Verification.key` → `claimKey`, `key` →
  `claim_key` (claims are still written with `key`).
- Why, as data: `Verification.why` → `reason`, `why` → `reason` (Rust:
  `Verification::reason`).
- Why, in an English sentence for logs and agents: `Verification.reason`
  → `reasonText`, `reason` → `reason_text` (Rust:
  `Verification::reason_text`).
- `Analysis.notYet`, always empty, is removed from Swift.

## 0.21.0

Breaking:

- An analysis's `incomplete` lists every stop it met, not only the
  first: a JSON array, always present (`[]` when complete), at the top
  level and in each section; `[Incomplete]` in Swift. A sample of a
  much-cited seed (`capped`) is no longer hidden behind a budget stop or
  a failure.
- Removed from the library: the unused `Capabilities` flags `citations`,
  `references` and `recommend` and their `Provider` methods,
  `ArxivId::is_old_style`, `ReplayClient::then_fail` and
  `Analysis::not_yet` (the app's `notYet` stays, always empty).
  `Engine::identify` returns an `IdentifyReport` with its usage.

Added:

- The app's search results say which filters were ignored
  (`ignoredFilters`); usage gives a source's daily budget and prepaid
  balance; cache stats count cached citation links; `analyse` takes how
  many related works to list (`relatedLimit`, 20); a stop says which
  related-works stage stopped (`stage`) and which source failed.

Fixed:

- A search naming no source asks Europe PMC before DataCite, in the order
  the search sources are listed.
- Search refuses what it couldn't search faithfully, rather than
  widening or narrowing it: work types that would be filter syntax
  (`book,is_oa:true`), terms with no letters or digits, a journal beside
  other terms on Crossref (which only ranks by it), and leaving out on
  OpenAlex a journal naming more sources than a filter takes. `<`, `>`
  and `=` are dropped from searched words.
- Europe PMC and DataCite bracket a query tree beside an expert query,
  and escape backslashes in DOIs. A none of a none means an any. Sorting
  newest first no longer changes what a tree can search.
- MCP budgets hold: a failed `identify` charges what it spent; calls at
  once pass a session's or a key's budget by one call at most, and a key
  runs at most four paid calls at once; spend the ledger couldn't save is
  kept and saved later.
- The MCP server: stopping refuses new requests at once, and a stop cut
  short finishes when called again; a session opening as its key is
  revoked is closed; a key may hold 16 sessions (then HTTP 429); activity
  the app is far behind on is dropped, not queued without limit; an app
  tool that times out is reported as of unknown outcome, to check before
  retrying.
- Related works read at most 75 pages of citing works however little
  each seed is cited, and the estimate agrees; works of unknown citation
  count are read, not taken as uncited; pages keep to the budget by what
  OpenAlex charges.
- A seed is `not_found` only once that's settled: a failure or the budget
  stopping a second ask says so. A daily cap stops an analysis as
  `budget`, not `provider_failed` (the CLI no longer exits
  "unavailable"). Preprints and published versions linked only through a
  third record count as one work. A stale cached record's references
  aren't cached as fresh. A lookup of 101 works counts one paid request.
- Odd one out says `no_reference_data`, not `no_links`, where a seed of
  unknown references may cite the work.
- A failed lookup behind `references` or a search by citations names its
  source and any daily cap reached; a spent quota with no stated reset
  says when it is tried again (`until`).
- `--style Foo.CSL` is read as a file. Counts given the app saturate
  rather than wrap.

## 0.20.1

Fixed:

- Standard journal abbreviations that leave out or join words ("Proc Biol
  Sci", "Philos Trans R Soc Lond B Biol Sci", "Acta Crystallogr D Biol
  Crystallogr", "Eur J Cardiothorac Surg") are no longer taken for another
  journal, so a correct citation using one verifies. A subject word left
  out still means another journal ("Am J Med" isn't the American Journal
  of Emergency Medicine).
- An author's initials or a word of the title no longer count as the
  journal ("SR" for Scientific Reports, "mice" for Medicine), nor outweigh
  the journal a reference names.
- Structured claims compare the journal as free-text references do, so a
  `container` the rules can't recognise no longer lowers a correct
  citation; only one that's clearly another journal is a `mismatch`.
- An OpenAlex work whose main copy is in a repository (PubMed Central,
  arXiv) gives the journal it appeared in, not the repository; an
  `article` in a book series is a chapter.
- A merged work's cited-by count no longer depends on the order sources
  answer in.
- Another edition of a cited book stays `plausible` when the claim gives
  the publisher as its container; a chapter cited from a book no longer
  makes another edition of the book plausible.
- More organisations ("Public Health England", "World Bank", "Cancer
  Research UK", "Sepsis Task Force") are no longer split into given and
  family names in exports.

## 0.20.0

Fixed:

- A citation naming the wrong journal no longer verifies (#80). The
  journal a reference cites is read where it can be told (the words
  before the volume and page, Vancouver or APA), and a journal article
  cited in a journal that's clearly another, or a preprint cited by
  journal, volume and page, is `plausible` at most, with
  `checks.container` a `mismatch` and a `journal` difference whose `cited`
  is the journal as cited. Abbreviations, "The", spelling variants and
  names inside names ("Proc Natl Acad Sci U S A") aren't another journal;
  books, proceedings and references without a clear journal are left
  alone.
- `read` carries the journal read from free text (`container`).
- APA references without an issue ("Journal Name, 146, 106274.") give
  their volume and page.
- One work shows the same cited-by count, open access and date whichever
  source's record won the merge (#81). Open access is the more
  informative (a free copy with a PDF over `is_oa: false`); between
  records of one version (a shared DOI or PMID), the cited-by count is
  OpenAlex's when one has it, else the larger, and `issued` the earliest
  date (online first), the more precise of dates that overlap, with the
  other year kept in `other_years`. `verify` now agrees with `lookup`,
  which asks OpenAlex first.

Changed:

- Search hits, and a candidate's `found_by` sightings, leave `score` out
  when the source gives none (OpenAlex sorted by citations), rather than
  `null` (#81). The MCP `search` output schema's `score` is a number, and
  optional, as before.
