//! Command-line surface. Help text is part of the product: agents read it,
//! so every command carries examples.

use clap::{Args, Parser, Subcommand, ValueEnum};

const EXIT_CODES: &str = "\
Exit codes:
  0  success
  1  internal error
  2  invalid usage or input (bad identifier, unknown option)
  3  one or more works not found
  4  provider unavailable (network, timeout, server error)
  5  throttled (rate limit or spent usage budget)
  6  credentials rejected
  7  unsupported by the enabled providers
  8  unexpected provider response
  9  a citation does not check out (verify: mismatch or only plausible;
     check: an entry reached --fail-on)

With several inputs (a batch on stdin), the exit code is the most serious
problem among them; results for every input are still written.

Environment:
  OPENALEX_API_KEY  OpenAlex key ($1/day free budget; $0.10/day without)
  ASPERO_MAILTO     contact address for polite API pools (Crossref)
  ASPERO_CACHE_DIR  where to keep the answer cache (default: platform cache dir)
  ASPERO_OPENALEX_CAP_USD  --openalex-cap-usd; ASPERO_OPENALEX_CAP still read
  ASPERO_OPENALEX_CREDIT_CAP_USD  --openalex-credit-cap-usd (default 0.25)
  ASPERO_DISABLED_SOURCES  --without
  ASPERO_CACHE_FOUND_DAYS, ASPERO_CACHE_NOT_FOUND_DAYS, ASPERO_CACHE_MAX_MB
                    --cache-found-days, --cache-not-found-days, --cache-max-mb

Answers are cached (records 7 days, not-found 1 day, searches 1 day,
references 30 days; --cache-found-days and --cache-not-found-days change the
first two, --cache-max-mb limits the size) and
served stale if a provider fails; JSON marks them \"served\": \"cache\"/\"stale\".
--fresh asks the providers past the cache, and caches their answers.";

/// What a bare `aspero` prints: the commands by purpose, a few examples,
/// and where to read more. `-h` and `--help` go further.
pub const OVERVIEW: &str = concat!(
    "aspero ",
    env!("CARGO_PKG_VERSION"),
    ": find and check scholarly references

Check
  verify <citation>     is this reference real, and are its details right?
  check <file>          every entry of a .bib, .ris or CSL-JSON file, or the
                        citations in a Word document

Find
  lookup <id>...        works by DOI, PMID, PMCID, arXiv, ISBN or OpenAlex ID
  search <keywords>     one source: keywords, --author/--title/--journal,
                        or --query for all/any/none
  identify <file>       which paper a PDF's first page is

Explore
  references <id>       the works a work cites
  analyse <ids|file>    a set's retracted references, odd ones out, probably
                        missing works, and related works

Also
  scan <files>          the identifiers mentioned in documents
  styles, budget, cache, mcp, licences

Examples
  aspero verify \"LeCun Y, Bengio Y, Hinton G. Deep learning. Nature 2015.\"
  aspero search \"sepsis fluid resuscitation\" --sort most-cited
  aspero check refs.bib
  aspero analyse refs.bib --kinds related,probably-missing

A table on a terminal, JSON when piped. More: aspero <command> --help;
every option, exit codes and environment: aspero --help
"
);

/// Below `-h`: where the rest is.
const MORE: &str = "\
More: aspero <command> --help. Every option, exit codes and environment: aspero --help";

#[derive(Debug, Parser)]
#[command(
    name = "aspero",
    version,
    about = "Find, resolve and verify scholarly literature",
    long_about = "Find, resolve and verify scholarly literature via OpenAlex and Crossref.\n\n\
        Output is JSON when stdout is not a terminal, so agents can pipe it.",
    after_help = MORE,
    after_long_help = EXIT_CODES,
    max_term_width = 100,
)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Args)]
pub struct Global {
    /// Output format. `auto`: tables on a terminal, JSON otherwise.
    #[arg(long, global = true, value_enum, default_value_t = Format::Auto)]
    pub format: Format,

    /// Include every known field, not just the lean default set. The
    /// JSON shape of works is in `aspero lookup --help`.
    #[arg(long, global = true)]
    pub full: bool,

    /// Log each provider request, cache hit, retry and engine call to
    /// stderr, timed from start, so concurrency and pacing are visible.
    /// `-vv` adds each request's URL, what each call was asked, and the
    /// HTTP stack's own debug output.
    #[arg(short, long, global = true, action = clap::ArgAction::Count, hide_short_help = true)]
    pub verbose: u8,

    /// Don't read or write the answer cache (its file still paces requests
    /// shared with other aspero processes).
    #[arg(long, global = true, help_heading = "Cache", hide_short_help = true)]
    pub no_cache: bool,

    /// Ask the providers again, past the cache, and cache their answers:
    /// for checking again before submitting. Where a provider fails, its
    /// cached answer is served, marked stale. Not with `--no-cache` (which
    /// neither reads nor writes the cache).
    #[arg(
        long,
        global = true,
        conflicts_with = "no_cache",
        help_heading = "Cache"
    )]
    pub fresh: bool,

    /// Include abstracts, looked up at other providers when the first one
    /// lacks it. JSON gives `abstract` (null if none exists) and
    /// `abstract_source`.
    #[arg(long = "abstract", global = true)]
    pub abstracts: bool,

    /// For `--format cite` (which it implies): a bundled style (`aspero
    /// styles` lists them) or a `.csl` file.
    #[arg(long, global = true, value_name = "ID|FILE")]
    pub style: Option<String>,

    /// The language of a style's terms ("et al."): `en-US` or `en-GB`. By
    /// default, the style's own.
    #[arg(long, global = true, hide_short_help = true)]
    pub locale: Option<String>,

    /// Stop OpenAlex's paid calls (searches, batch lookups) once today's
    /// use, as OpenAlex reports it for the key (shared with anything else
    /// using it), reaches this many USD, until midnight UTC. Lookups (free)
    /// go on, checks fall back to the free sources, and a search that needs
    /// OpenAlex fails (exit 5). `aspero budget` shows today's use;
    /// `aspero budget --help` the four cases with the credit cap.
    #[arg(
        long,
        global = true,
        value_name = "USD",
        env = "ASPERO_OPENALEX_CAP_USD",
        alias = "openalex-cap",
        value_parser = cap,
        help_heading = "Sources and budget",
        hide_short_help = true
    )]
    pub openalex_cap_usd: Option<f64>,

    /// Once OpenAlex's free allowance is all used today (by anything using
    /// the key), spend prepaid credit only while the credit aspero spent
    /// here today (through this cache file, not other tools on the key) is
    /// under this many USD; then stop until midnight UTC (exit 5). 0 never
    /// spends credit. Default: 0.25.
    #[arg(
        long,
        global = true,
        value_name = "USD",
        env = "ASPERO_OPENALEX_CREDIT_CAP_USD",
        value_parser = cap,
        help_heading = "Sources and budget",
        hide_short_help = true
    )]
    pub openalex_credit_cap_usd: Option<f64>,

    /// Sources never to ask, for lookups, checks or searches: openalex,
    /// crossref, datacite, doi, europepmc, openlibrary (comma-separated or
    /// repeated). Checks carry on with the rest; a search naming one fails.
    #[arg(
        long,
        global = true,
        value_name = "SOURCES",
        env = "ASPERO_DISABLED_SOURCES",
        value_delimiter = ',',
        help_heading = "Sources and budget",
        hide_short_help = true
    )]
    pub without: Vec<String>,

    /// Days a found record (with its notices) is trusted before the source
    /// is asked again; older, it's still served if the source fails.
    #[arg(
        long,
        global = true,
        value_name = "DAYS",
        env = "ASPERO_CACHE_FOUND_DAYS",
        default_value_t = 7,
        help_heading = "Cache",
        hide_short_help = true
    )]
    pub cache_found_days: u32,

    /// Days a "not found" is trusted before asking again.
    #[arg(
        long,
        global = true,
        value_name = "DAYS",
        env = "ASPERO_CACHE_NOT_FOUND_DAYS",
        default_value_t = 1,
        help_heading = "Cache",
        hide_short_help = true
    )]
    pub cache_not_found_days: u32,

    /// Limit the cache to this many MB (1,000,000 bytes): past it, the least
    /// recently used answers go first. `aspero cache stats` shows its size.
    #[arg(
        long,
        global = true,
        value_name = "MB",
        env = "ASPERO_CACHE_MAX_MB",
        value_parser = clap::value_parser!(u64).range(1..),
        help_heading = "Cache",
        hide_short_help = true
    )]
    pub cache_max_mb: Option<u64>,
}

impl Global {
    /// How long cached answers are trusted.
    pub fn cache_policy(&self) -> aspero_engine::CachePolicy {
        aspero_engine::CachePolicy::from_days(self.cache_found_days, self.cache_not_found_days)
    }

    /// The cache's size limit in bytes.
    pub fn cache_max_bytes(&self) -> Option<u64> {
        self.cache_max_mb.map(aspero_engine::megabytes)
    }

    /// The OpenAlex daily cap: `--openalex-cap-usd` or
    /// `ASPERO_OPENALEX_CAP_USD`, else the old `ASPERO_OPENALEX_CAP`, still
    /// read so a cap set under that name isn't lost.
    pub fn openalex_daily_cap_usd(&self) -> Result<Option<f64>, String> {
        or_old_cap(
            self.openalex_cap_usd,
            std::env::var(OLD_CAP).ok().as_deref(),
        )
    }
}

/// The OpenAlex daily cap's environment variable before it said USD.
const OLD_CAP: &str = "ASPERO_OPENALEX_CAP";

/// The cap given under its new name, else `old` (blank is unset), read as
/// `--openalex-cap-usd` reads it.
fn or_old_cap(given: Option<f64>, old: Option<&str>) -> Result<Option<f64>, String> {
    match (given, old.filter(|v| !v.trim().is_empty())) {
        (Some(usd), _) => Ok(Some(usd)),
        (None, Some(old)) => cap(old).map(Some).map_err(|e| format!("{OLD_CAP}: {e}")),
        (None, None) => Ok(None),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Auto,
    Json,
    /// One JSON object per line (per work or per candidate).
    Jsonl,
    /// Aligned columns for list-shaped results; single results as text.
    Table,
    /// A readable report: each result in detail.
    Text,
    /// The works found as BibTeX entries (lookup, search, verify).
    Bibtex,
    /// The works found as RIS records (lookup, search, verify).
    Ris,
    /// The works found as one CSL-JSON array (lookup, search, verify).
    CslJson,
    /// The works found as a reference list in `--style` (lookup, search,
    /// verify).
    Cite,
}

impl Format {
    /// Meant for people (table or text) rather than programs.
    pub fn is_human(self) -> bool {
        matches!(self, Format::Table | Format::Text)
    }

    /// The works found, for a reference manager.
    pub fn is_export(self) -> bool {
        matches!(
            self,
            Format::Bibtex | Format::Ris | Format::CslJson | Format::Cite
        )
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Look up works by identifier.
    #[command(after_help = "\
Accepts DOIs, arXiv IDs, PMIDs, PMCIDs, NCBI Bookshelf IDs, ISBNs, OpenAlex
IDs, Elsevier PIIs and their URLs, bare or prefixed; also publishers' article
pages: a DOI in the path (…/10.3389/fneur.2019.01343/full, page suffixes
dropped), Nature's (nature.com/articles/nature14539 is its DOI), and
ScienceDirect, Cell and Lancet pages by PII (looked up as the DOI Crossref
gives for it):
  10.1038/nature14539   doi:10.1038/nature14539   https://doi.org/10.1038/nature14539
  arXiv:1706.03762v5    https://arxiv.org/abs/1706.03762
  pmid:26017442         PMC6716493   NBK526056   W2919115771
  pii:S0140-6736(20)30183-5   https://www.sciencedirect.com/science/article/pii/S2772940026000032

Bare digits are ambiguous; prefix them (pmid:, corpusid:).

JSON works:
  canonical_id the work's key, the same whichever of its IDs found it (a
               DOI, else arXiv, PMID, PMCID, …): dedupe works on it
  authors      [{\"name\": \"Yann LeCun\", \"orcid\": \"...\"}, ...], the same
               shape with or without --full (which adds given and family)
  notices      editorial notices about the work: [{\"kind\": \"retraction\", \"notice\":
               \"doi:...\", \"date\": \"...\", \"source\": \"...\"}]; kinds:
               retraction, withdrawal, expression_of_concern, correction,
               new_version (superseded; the notice is the newer work), …
               Rows sharing a `notice` are one event reported by several
               sources (or found via several identifiers): dedupe on it. A
               notice that is itself flagged names itself as `notice`.
               With --full, `date` is when the notice appeared (online or
               print, whichever first); `deposited` is the date the source
               gave, when later (often the issue's). Both come from the
               notice deposit and the registry's record of the notice, so
               they can differ from looking up the notice DOI itself when
               another provider answers that wrongly; --full then shows
               `disagreements` there.
  issued       the publication date, as precise as known (\"2016-07-04\",
               \"2016\"): the year is its first four digits; there is no
               separate `year`
  type         CSL types; notices themselves are \"erratum\" or \"retraction\"
  study_kinds  review, systematic_review, meta_analysis, trial or
               randomised_trial, the broader beside the particular; absent
               where no source says, not only for a work that's neither
  notice_for   for a notice itself, the works it updates: [{\"kind\",
               \"work\", \"date\", \"source\"}]
  open_access  whether a free, legal copy exists: {\"is_oa\": true,
               \"status\": gold|diamond|hybrid|bronze|green|closed, \"pdf_url\",
               \"url\", \"license\", \"version\", \"source\", \"free_copy\"};
               absent if unknown. \"closed\" means no free copy is known to
               the source (OpenAlex carries Unpaywall's data), not that none
               exists. Without `pdf_url` only a page is known (`url`): a
               repository's record may hold no file, and publishers' pages
               often turn scripts away. `free_copy` says which: \"pdf\" (a
               `pdf_url` a program can fetch, as far as is known),
               \"browser_only\" (free, but only a page, or a PDF link that
               turns programs away: PubMed Central's, Europe PMC's and
               many publishers', NEJM's, JAMA's, the Lancet's, Wiley's), or
               \"none\". With --full, `copies` lists every free copy known,
               the best first: [{\"host\", \"host_type\": publisher|repository,
               \"url\", \"pdf_url\", \"license\", \"version\", \"source\",
               \"free_copy\"}], for when the best can't be had
  `lookup --full` also asks Crossref for notices in both directions,
  Europe PMC for PubMed's (a work with a PMID or PMCID), and other
  providers for open access when the first didn't say. A free copy
  on PubMed Central without a fetchable PDF is asked about at PMC's open
  data on AWS (pmc-oa-opendata.s3.amazonaws.com; only the PMCID is sent),
  which has the PDFs of PMC's open-access articles. A superseded
  work's result gains `latest`: the newest version, following the chain
  (Cochrane .pub5 → .pub6 → .pub7). A record that contradicts the DOI's
  registry (Crossref) on year, volume, page or title gains `disagreements`:
  [{\"field\": \"page\", \"value\": \"1541\", \"crossref\": \"1823\"}]; aggregators
  occasionally merge two works into one record.

Examples:
  aspero lookup 10.1038/nature14539 arXiv:1706.03762
  cat dois.txt | aspero lookup -        # one identifier per line
  aspero scan --format jsonl notes.md | aspero lookup -   # or JSON lines with an \"id\"
  aspero lookup --format jsonl W2919115771")]
    #[command(display_order = 3)]
    Lookup {
        /// Identifiers; `-` (or none, when piped) reads one per line from stdin.
        ids: Vec<String>,
    },

    /// Search one provider by keywords, author, title or journal.
    #[command(after_help = "\
Searches are not interchangeable across providers (rankings differ), so one
provider answers: --source, or the first that can search the whole of it
(its --query tree, --since, fields and --sort), in the order openalex,
crossref, datacite, europepmc, openlibrary; if none can, the first's reason.

Filters a provider can't apply are reported in `ignored_filters`, never
silently dropped. A provider that can't search by --author, --title,
--container or the --sort asked for fails instead. OpenAlex searches cost
$0.001 each, and a --container search one more.

--query takes the search as a JSON tree instead of keywords and fields: all,
any and none of terms (keywords, title, author, container, abstract,
author_id; \"phrase\": true for the words together), works by identifier
(id: a DOI, pmid:, pmcid:, arXiv:, an OpenAlex W… id or an ISBN, as each
provider takes them), filters (years, type, open_access, language,
not_retracted, has_abstract, study_kind) and relations (cites, cited_by, any
identifier: OpenAlex only). A provider that can't say the tree fails and
says why. study_kind is review, systematic_review, meta_analysis, trial or
randomised_trial: Europe PMC has all five, OpenAlex review alone.

A * ending a word of three letters or more, in keywords, --title, --author,
--container or a tree's terms, truncates it: ventilat* finds ventilation,
ventilator and the rest. OpenAlex, Europe PMC and DataCite can, though not
inside a phrase (nor OpenAlex in a container); a provider that can't fails
and says why. In an any with a truncated word, OpenAlex matches the other
words only as written, not their plurals.

--since keeps works the provider added on or after a day (Crossref: first
deposited; DataCite: registered; Europe PMC: first indexed), however old,
so a search run again finds what's new. Without --source, the first
provider that can answers; OpenAlex (it needs a paid plan) and Open
Library can't, and fail rather than ignore it.

JSON: {provider, total, hits: [{rank, score, work}], ignored_filters,
served, next_cursor, next_command, usage}; a hit's score is the source's
own, left out when it gives none. --format jsonl prints each hit on a
line, as {rank, score, work}: `aspero search x --format jsonl | jq
'.work.ids'`.

Examples:
  aspero search \"retrieval augmented generation\" --year 2020.. --limit 5
  aspero search transformer --source crossref --type article-journal
  aspero search --author lecun --title \"deep learning\" --sort most-cited
  aspero search \"protein folding\" --oa --cursor <next_cursor from last page>
  aspero search --query '{\"all\": [{\"title\": \"alphafold\"}, {\"not_retracted\": true}]}'
  aspero search --source europepmc --query '{\"any\": [{\"title\": \"sepsis\"}, {\"abstract\": \"septic shock\", \"phrase\": true}]}'
  aspero search --query '{\"all\": [{\"cites\": \"10.1038/nature14539\"}, {\"title\": \"survey\"}]}'
  aspero search --query '{\"all\": [{\"id\": \"10.1038/nature14539\"}, {\"not_retracted\": true}]}'
  aspero search --source europepmc --query '{\"all\": [{\"any\": [{\"id\": \"pmid:26017442\"}, {\"id\": \"PMC7254481\"}]}, {\"years\": 2015}]}'
  aspero search sepsis --since 2026-11-01 --source europepmc
  aspero search '\"sedation interruption\" ventilat*'")]
    #[command(display_order = 4)]
    Search {
        /// Keywords; may be left out when --author, --title, --container or
        /// --query is given.
        #[arg(required_unless_present_any = ["author", "title", "container", "tree"], default_value = "")]
        query: String,
        #[command(flatten)]
        options: SearchOptions,
    },

    /// Rank candidate works for a citation, with per-field checks.
    #[command(after_help = "\
The citation can be free text in any style, an identifier, structured
fields, or a mix. Candidates come from identifier lookups, Crossref's
citation matcher and OpenAlex title searches; records sharing an
identifier are merged. Each is scored on title, authors and year.

Use `verify` for a yes/no answer; `resolve` shows every candidate.

Examples:
  aspero resolve \"LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015\"
  aspero resolve --title \"Attention is all you need\" --author Vaswani --year 2017")]
    #[command(display_order = 8)]
    Resolve {
        #[command(flatten)]
        claim: ClaimArgs,
    },

    /// Check that a citation is real, and that its details agree.
    #[command(after_help = "\
Verdicts:
  verified      a matching work exists (and so do its claimed identifiers)
  plausible     a work partly matches; check the details          (exit 9)
  mismatch      the claimed DOI/arXiv ID doesn't exist or is another
                work's; `reason_text` names the work the citation matches
                                                                   (exit 9)
  not_found     no matching work                                   (exit 3)
  unverifiable  providers failed                                   (exit 4)

A wrong year is treated as a strong mismatch: re-deposits of famous papers
exist with the same title and authors but a different year.

Stops early when the claim's identifiers, or two providers, confirm a match;
otherwise OpenAlex title searches run too ($0.001 each, at most two per claim).

Batch input on stdin (`verify -`, or `verify` alone when piped, as `lookup`
reads it), one claim per line: a free-text reference, or a JSON object of
what you know (more reliable than text):
  {\"key\": \"pe.md:7\", \"title\": \"...\", \"authors\": [\"Meyer G\"], \"year\": 2014,
   \"journal\": \"N Engl J Med\", \"volume\": 370, \"page\": \"1402-11\", \"doi\": \"...\"}
  keys: text, title, authors, year, journal (or container), volume, page,
        doi, arxiv, id, ids, site (see below), and key: anything, echoed
        back untouched as claim_key
Unknown keys are refused. To paste a reference list as it is (numbered,
one per paragraph, wrapped), use --split instead. With --format jsonl, one result per line as
each finishes, in any order: match them up by `input` or `claim_key`. Each
also carries the `claim` as understood. Other formats keep input order.

The journal, volume and first page are checked too, from fields or from
the text (\"N Engl J Med 2017;376:2545\"). A different volume or page makes
a match plausible at best; it also tells an article from replies to it.

An article page, as a browser shows it: --url is its address, --html its
markup (the page saved as HTML, or its <head>; `-` reads stdin), and
--title the title the browser gave it (a window's or a dragged link's).
The claim is read from the page, offline, each field from the first that
has it: Highwire citation_* tags, PRISM, Dublin Core, schema.org JSON-LD;
then og:title or <title> without the site's name (\" | JAMA | JAMA
Network\"); then --title, unless it's link text (\"Full Text\", \"PDF\") or
too short; and the address's identifiers. The identifiers found are
claimed. JSON gives `page_source`, what answered: highwire, prism,
dublin_core, json_ld, title, title_hint or url. Exits 3 when the page
doesn't say which work it is.

A page that isn't a scholarly work's (no identifier, citation tags or
scholarly JSON-LD, and not on a publisher's site: a Wikipedia article, a
news story, guidance) is a web page: nothing is verified, and its record
is shown (title, site, canonical address, authors, dates, language, and
its key, `url:` and the address). With --format bibtex, ris, csl-json or
cite it's written out as a web page, read on --accessed (today by
default).

The page's site (--site for other claims, `site` in JSON) is a hint of
its publisher, never the journal: for a claim without identifiers, its
publisher's own works are searched for the title too (Crossref, free),
and between works that match about as well the publisher's is chosen
(JSON: `chosen_by_site`). It never makes a match verified on its own.

A verdict that looks wrong: --report adds, after each result, a link to a
new GitHub issue with the wrong-verdict form filled in (the citation, the
verdict, the JSON output shortened to fit, the version); JSON gives it as
`report_url`. Nothing is sent: open it if you choose, and read it first,
as issues are public. How verdicts are measured:
https://github.com/transilluminate/aspero/blob/main/docs/accuracy.md

Examples:
  aspero verify \"Vaswani et al. 2017. Attention is all you need. arXiv:1706.03762\"
  aspero verify --title \"Deep learning\" --author LeCun --year 2015 --id 10.1038/nature14539
  aspero verify --title \"Fibrinolysis for patients with intermediate-risk pulmonary embolism\" --journal \"N Engl J Med\" --volume 370 --page 1402
  aspero verify --format jsonl - < citations.jsonl
  pbpaste | aspero verify --split -
  aspero verify --html page.html --url https://jamanetwork.com/journals/jama/fullarticle/2856706
  aspero verify --url https://www.sciencedirect.com/science/article/pii/S2772940026000032 --title \"Air pollution and stroke - ScienceDirect\"
  aspero verify --report \"Smith J. A study it got wrong. 2020\"")]
    #[command(display_order = 1)]
    Verify {
        #[command(flatten)]
        claim: ClaimArgs,
        #[command(flatten)]
        page: PageArgs,
        /// After each result, a link to report a wrong verdict: a new
        /// GitHub issue, filled in. Nothing is sent.
        #[arg(long)]
        report: bool,
    },

    /// Check every entry of a reference file or Word document.
    ///
    /// Check every entry of a BibTeX/BibLaTeX, RIS or CSL-JSON file, or the
    /// Zotero or Mendeley citations in a Word document, CI-style.
    #[command(after_help = "\
The format is told from the contents; a .docx file's citations are read
from the fields Zotero and Mendeley keep in it. Each entry's title, authors, year,
journal, volume, pages and identifiers (DOI, arXiv, PMID, ISBN, and those
in URLs) are verified, then reported with fixes:
  error    retracted or withdrawn; not found; identifier wrong or
           nonexistent (with the right one); year off by more than one
  warning  expression of concern; only a plausible match; duplicate
           entries; providers failed
  info     add a DOI the entry lacks; year off by one (often preprint vs
           published, or online vs print); a published correction

Exits 9 if any entry reaches --fail-on (default: error), so it can gate a
pre-commit hook or CI job. JSON output has a summary and every finding.

Examples:
  aspero check refs.bib
  aspero check paper.docx
  aspero check --fail-on warning --format json thesis.bib > report.json
  cat refs.bib | aspero check -")]
    #[command(display_order = 2)]
    Check {
        /// The .bib file; `-` reads stdin.
        path: String,
        /// Lowest severity that makes the check fail (exit 9).
        #[arg(long, value_enum, default_value_t = FailOn::Error)]
        fail_on: FailOn,
        /// Results per provider search.
        #[arg(long, default_value_t = aspero_engine::SEARCH_LIMIT)]
        limit: u32,
    },

    /// A work's references: the works it cites, one step out.
    #[command(after_help = "\
References come from OpenAlex, by OpenAlex work id; the work may be named by
any identifier `lookup` takes. Each page's works are looked up in batches
of up to 100 (a batch costs $0.0001; a page of one is free).

`coverage` is `known` when OpenAlex lists the work's references, `unknown`
when it has no reference data for it (often books and older work, or
publishers that deposit none). OpenAlex gives an empty list for both, so an
empty list reads as unknown, never as \"cites nothing\". `total` is how many;
the references come in OpenAlex's order (by id, not as the work lists them).

References are cached for 30 days.

Examples:
  aspero references 10.1038/nature14539
  aspero references W2919115771 --limit 100 --cursor 25")]
    #[command(display_order = 6)]
    References {
        /// The work: a DOI, PMID, arXiv ID, OpenAlex ID, ….
        id: String,
        /// References per page.
        #[arg(long, default_value_t = 25)]
        limit: u32,
        /// Continue from a previous page's `next_cursor`.
        #[arg(long)]
        cursor: Option<String>,
    },

    /// Check and extend a set of works via their citations.
    #[command(
        alias = "analyze",
        after_help = "\
The set is identifiers (arguments, or one per stdin line), or a .bib, .ris
or CSL-JSON file whose entries' identifiers are used (entries without one
are listed as skipped seeds). Each seed is resolved to an OpenAlex work
cheaply: from the cache, else in batches, asked once (no retries). Each
reports its OpenAlex `id` and `references` (a count, or \"unknown\"), or
why it didn't resolve: invalid_id, unsupported_id (OpenAlex can't look up
ISBNs), not_found, provider_failed, over_budget. Seeds that are one work (a
preprint and its published version: a shared DOI, PMID or arXiv ID, or the
same title, first author and year ±1) count once (`same_as`).

Analyses (--kinds, comma-separated):
  retracted         which seed cites which retracted or withdrawn work: the
                    seeds' references checked at OpenAlex, 100 per request
                    ($0.0001), and against notices already cached (Crossref)
  odd-one-out       seeds linked to no other seed: citing none, cited by
                    none, sharing no references. `no_links`, or
                    `no_reference_data` when its references are unknown
                    (unless another seed cites it: then it isn't odd), or
                    a seed whose references are unknown may cite it
  probably-missing  works at least two seeds cite that the set lacks, most
                    cited first, the best --limit looked up in one request:
                    `cited_by` (seed indexes) and `count`
  related           works around the set, the best --limit: co-cited with it
                    (`co_cited_with`: citing works read that cite it and a
                    seed) and sharing its references (`shared_references`,
                    from two), each as a share of the highest, weighted
                    0.8 and 0.2 into `score` (in which each citing work
                    counts 1/√ of its references, so a handbook listing
                    hundreds counts for little); `seeds` link it. From the
                    works citing the set, 200 per $0.0001 page: a seed
                    cited more than 1,000 times is sampled (its 1,000 most
                    cited citing works; `incomplete: [{kind: capped}]`), at
                    most 75 pages in all, plus 5 of works citing the set's
                    most shared references. A set of 25 works cited 300
                    times each costs about $0.006. Not run unless asked for

Costs are fractions of a cent for a set of 50: --estimate says what a run
would cost without paid requests (seeds are resolved from the cache and
free lookups, so the run finds them cached). --budget stops before any
request that could spend more; what was stopped says how far it got:
`complete: false`, and `incomplete` lists every stop (empty when
complete), each `{kind: budget|provider_failed|capped, done, total}`.
Related works add the `stage` that stopped, which `done`
and `total` then count: `citing` (citing works read), `coupling` (pages
of works citing the shared references) or `lookup` (works looked up);
and a failure, the `provider` (its error is logged to stderr). Without
OPENALEX_API_KEY, OpenAlex gives only first pages: each seed's 200 most
cited citing works (`capped`).

--format jsonl prints a line per seed and per finding, each tagged with
its `section` (seed, retracted, odd_one_out, probably_missing, related)
beside the fields JSON gives it, then a `summary` line: with_references,
complete, incomplete, estimate, usage, and each analysis' own complete
and incomplete under its name. `jq 'select(.section == \"related\") |
.work.title'` lists related works' titles.

Examples:
  aspero analyse 10.1038/nature14539 10.1145/3065386 W2194775991
  aspero analyse refs.bib --kinds retracted,odd-one-out
  aspero analyse refs.bib --estimate
  aspero analyse refs.bib --kinds related --limit 10
  aspero analyse --budget 0.01 --limit 50 - < dois.txt"
    )]
    #[command(display_order = 7)]
    Analyse {
        /// Identifiers, or one .bib/.ris/CSL-JSON file; `-` (or none, when
        /// piped) reads identifiers from stdin, one per line.
        inputs: Vec<String>,
        /// The analyses to run, comma-separated, as in `--kinds
        /// related,probably-missing` (or repeated). [default:
        /// retracted,odd-one-out,probably-missing]
        #[arg(long, value_enum, value_delimiter = ',', value_name = "KIND,...")]
        kinds: Vec<AnalysisArg>,
        /// Probably-missing and related works to list.
        #[arg(long, default_value_t = 20)]
        limit: u32,
        /// The most to spend, in US dollars (OpenAlex).
        #[arg(long, value_name = "USD")]
        budget: Option<f64>,
        /// Say what it would cost, without paid requests.
        #[arg(long)]
        estimate: bool,
    },

    /// List the identifiers in documents, without looking them up.
    #[command(after_help = "\
Finds DOIs, PMIDs, PMCIDs, NCBI Bookshelf IDs (NBK…), arXiv IDs, ISBNs and
Elsevier PIIs in text or Markdown: one record per mention, with file, line,
column, the identifier, the text as written and its line for context, and
\"from_url\": true when it was read from a web address. Which mentions
matter is yours to decide; scan only says what is a valid identifier.
`id` is canonical (doi:10.1056/nejmoa1302097) and equals `lookup`'s `id`
for the same identifier: join results on it.

Cleaned like pasted input: wrapping brackets, quotes and emphasis and
trailing punctuation are dropped, brackets inside a DOI kept
(10.1016/S0140-6736(10)60835-5). Markdown links and tables are split.
Publisher URLs give their DOI without page suffixes (/full, /pdf, .pdf);
Nature's pages their DOI, ScienceDirect, Cell and Lancet pages their PII.
DOIs, PMC… and NBK… count anywhere; PMIDs, ISBNs and arXiv IDs only when
labelled (PMID: 123, ISBN 978-…), prefixed (arXiv:…) or as URLs. A DOI
or URL broken across lines, or spaced out after its punctuation as some
PDF copies are (https:// doi. org/ 10. …), is rejoined. Nothing is
fetched.

Examples:
  aspero scan notes/*.md
  aspero scan --format jsonl page.md | aspero lookup -    # results echo each mention as `from`
  pdftotext paper.pdf - | aspero scan -")]
    #[command(display_order = 9)]
    Scan {
        /// Text or Markdown files; `-` (or none, when piped) reads stdin.
        files: Vec<std::path::PathBuf>,
    },

    /// Which work a document is, from its first page's text.
    #[command(after_help = "\
A first page prints the paper's own DOI, but often others too (the
journal's, data, a related article, the first references), so none is
taken on trust. Each identifier on the page, those in the header and
footer first (at most six), is looked up, and its work must be confirmed:
by --title-hint (the largest type at the top of the page) or --title (the
file's title metadata, ignored when junk such as \"Microsoft Word -
draft3.docx\"), or by its own title and first author appearing on the page.
With none confirmed, the title and the top of the page are verified as a
citation. `decided_by` says which: identifier_and_title,
identifier_and_page, only_identifier (the page's one identifier, no title
to check) or title_search. Exits 3 when nothing is sure enough.

Examples:
  pdftotext -l 1 paper.pdf - | aspero identify --title \"$(pdfinfo paper.pdf | sed -n 's/^Title: *//p')\"
  aspero identify page1.txt --title-hint 'Deep learning'")]
    #[command(display_order = 5)]
    Identify {
        /// The first page as text; `-` (or none, when piped) reads stdin.
        file: Option<std::path::PathBuf>,
        /// The document's title metadata (ignored when junk).
        #[arg(long)]
        title: Option<String>,
        /// The largest type at the top of the page.
        #[arg(long)]
        title_hint: Option<String>,
    },

    /// Serve aspero's tools to AI agents (MCP, over stdio).
    #[command(after_help = "\
Speaks MCP on stdin and stdout (logs go to stderr), for an agent to launch.
With Claude Code, for example:
  claude mcp add aspero -- aspero mcp
  claude mcp add aspero -- aspero mcp --budget 0.5

Tools: search (a query tree, as `search --query` takes, or keywords),
search_supports, lookup, verify (one citation or a batch), identify (a
first page's text), citing_works and references (works citing a work, and its
references), analyse (a set of works, as `aspero analyse`). Each answers in
the JSON shapes the other commands print, cut down for an agent (a hit's
first three authors, by name), with a short text summary; `full` gives
every field.

Spending: OpenAlex searches cost $0.001 each, analyse's list calls $0.0001
each within its own budget (lookups are free). Each
session, one connection, may spend up to --budget (USD); once it has, tools
that may spend are refused with a budget error. Every result reports its
own usage and the session's spend so far.

Same environment (keys and contact address, as the agent passes them on),
cache and pacing as the other commands; -v logs requests to stderr. Exits
when stdin closes.")]
    #[command(display_order = 13)]
    Mcp {
        /// The most one session may spend, in USD.
        #[arg(long, value_name = "USD", default_value_t = aspero_mcp::DEFAULT_BUDGET_USD, value_parser = budget)]
        budget: f64,
    },

    /// Show what's used and left of OpenAlex's daily allowance and credit.
    #[command(after_help = "\
With OPENALEX_API_KEY set, asks OpenAlex's /rate-limit, which costs nothing:
  openalex: free allowance $0.0498 of $1.00 used today (cap $0.50), resets
  00:00 UTC; credit $0.0300 spent today, $0.0100 here (cap $0.25), $4.97
  left, expires 2027-02-14; searches $0.001 each, about 450 left today

Without a key, /rate-limit doesn't answer, so one work is looked up alone,
past the cache (free), and its response's headers say the budget:
  openalex: free allowance $0.0153 of $0.10 used today (no key), resets
  00:00 UTC; no prepaid credit (cap $0.25 a day)
JSON: {\"budgets\": [{\"provider\", \"limit_usd\", \"spent_usd\",
\"remaining_usd\", \"allowance_cap_usd\", \"prepaid_spent_today_usd\",
\"credit_spent_today_here_usd\", \"credit_cap_usd\",
\"prepaid_remaining_usd\", \"prepaid_expires_at\", \"spendable_today_usd\",
\"search_price_usd\", \"searches_left_today\", \"prices_usd\": {\"search\":
0.001, ...}, \"resets_at\", \"seen_at\"}]}, and \"key\": false without one.

Credit \"spent today\" counts everything using the key; \"here\" counts only
what aspero's own calls were charged through this cache file (the CLI, the
MCP server, apps sharing it), once the allowance was used up. OpenAlex gives
one key per account, shared by your scripts and other tools, so the credit
cap counts \"here\": other tools' credit never stops aspero.

The prices are OpenAlex's own (/rate-limit, so with a key). Searches left:
what paid calls may still spend today under the caps (the allowance left,
held to --openalex-cap-usd; then, once the allowance would be used up,
credit left, held to --openalex-credit-cap-usd less the credit spent here
today), divided by the search price, rounded down.

Paid calls (searches, batch lookups), with \"used\" counting everything
using the key, not just aspero:
  a. free allowance used today < --openalex-cap-usd: the allowance is used
  b. --openalex-cap-usd <= used < the allowance: stop (the rest is held
     back for other tools)
  c. the allowance all gone (by anything) and credit spent here today <
     --openalex-credit-cap-usd (default $0.25): credit is used, to the cap
  d. the allowance gone and credit spent here today >= the credit cap: stop
     until the reset (midnight UTC)
With an allowance cap below the allowance, aspero never takes the key into
credit itself; only other tools can. A stop is exit 5; free lookups go on.
Two overshoots: a call is checked before it's sent and its cost known only
after, so the last call (or calls in flight together) can pass a cap by
their own cost; and other tools' spending shows only in the next response,
so one call can land on credit even with a credit cap of 0. Credit spent
today is told from the balance (OpenAlex doesn't say it): if the day's
first balance is seen part-way through, what was spent before is missed.

Examples:
  aspero budget
  aspero budget --format json")]
    #[command(display_order = 11)]
    Budget,

    /// Inspect or empty the answer cache.
    #[command(display_order = 12)]
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },

    /// List the bundled citation styles for `--format cite`.
    #[command(after_help = "\
Any independent CSL style also works: pass its .csl file to --style. Styles
from https://github.com/citation-style-language/styles are licensed under
CC BY-SA 3.0; --credits lists the bundled ones' authors.

Examples:
  aspero styles
  aspero lookup --style vancouver 10.1038/nature14539
  aspero verify --style apa --format cite - < citations.txt
  aspero lookup --style ~/styles/the-lancet.csl 10.1038/nature14539")]
    #[command(display_order = 10)]
    Styles {
        /// Print the bundled styles' license and authors.
        #[arg(long)]
        credits: bool,
    },

    /// List the crates and data aspero is built from, and their licences.
    #[command(
        alias = "licenses",
        after_help = "\
Every Rust crate in this binary (aspero's own among them), with its version
and SPDX licence, and the bundled citation styles and locales (CC BY-SA
3.0). --full prints the third-party notices instead: each licence text once,
after the crates under it and their copyright lines. JSON: {\"dependencies\":
[{\"name\", \"version\", \"license\", \"repository\"}]}, or with --full
{\"notices\": \"...\"}.

Examples:
  aspero licences
  aspero licences --full > THIRD-PARTY-NOTICES.txt
  aspero licences --format json"
    )]
    #[command(display_order = 14)]
    Licences,
}

/// `--openalex-cap-usd`: zero or more dollars.
fn cap(s: &str) -> Result<f64, String> {
    match s.trim().parse::<f64>() {
        Ok(usd) if usd.is_finite() && usd >= 0.0 => Ok(usd),
        _ => Err(format!("{s:?} is not an amount of USD")),
    }
}

/// `--budget`: a positive number of dollars.
fn budget(s: &str) -> Result<f64, String> {
    match s.parse::<f64>() {
        Ok(usd) if usd.is_finite() && usd > 0.0 => Ok(usd),
        _ => Err(format!("{s:?} is not a positive amount of USD")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SortBy {
    /// Best match first.
    Relevance,
    /// Most recently published first.
    Newest,
    MostCited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum AnalysisArg {
    /// Which seed cites which retracted work.
    Retracted,
    /// Seeds linked to no other seed.
    OddOneOut,
    /// Works several seeds cite that the set lacks.
    ProbablyMissing,
    /// Works around the set, by co-citation and bibliographic coupling.
    Related,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FailOn {
    Error,
    Warning,
    Info,
    Never,
}

#[derive(Debug, Subcommand)]
pub enum CacheAction {
    /// Show what the cache holds.
    Stats,
    /// Empty the cache.
    Clear,
    /// Print the cache file's path.
    Path,
}

/// A citation claim: free text and/or fields.
#[derive(Debug, Args)]
pub struct ClaimArgs {
    /// The citation as free text or an identifier; `-` (or none, with no
    /// fields given, when piped) reads one claim per stdin line.
    pub text: Option<String>,
    /// Claimed title.
    #[arg(long)]
    pub title: Option<String>,
    /// Claimed author (repeatable), e.g. "Vaswani, A." or "Ashish Vaswani".
    #[arg(long = "author")]
    pub authors: Vec<String>,
    /// Claimed publication year.
    #[arg(long)]
    pub year: Option<i16>,
    /// Claimed journal, full or abbreviated ("N Engl J Med").
    #[arg(long, visible_alias = "container")]
    pub journal: Option<String>,
    /// Claimed volume.
    #[arg(long)]
    pub volume: Option<String>,
    /// Claimed first page (or page range).
    #[arg(long, visible_alias = "pages")]
    pub page: Option<String>,
    /// Claimed identifier (repeatable): DOI, arXiv ID, PMID, URL...
    #[arg(long = "id")]
    pub ids: Vec<String>,
    /// The site the citation was found on ("jamanetwork.com", or a page's
    /// address): a hint of the publisher, for a claim without identifiers.
    #[arg(long, value_name = "HOST")]
    pub site: Option<String>,
    /// Results per provider search.
    #[arg(long, default_value_t = aspero_engine::SEARCH_LIMIT)]
    pub limit: u32,
    /// Split the text (or stdin, with `-`) into references, as pasted from
    /// a reference list: numbered, bulleted, one per paragraph or line,
    /// wrapped lines rejoined.
    #[arg(long, conflicts_with_all = ["title", "authors", "year", "journal", "volume", "page", "ids", "site"])]
    pub split: bool,
}

/// `verify`'s article page: its address and markup (and `--title`).
#[derive(Debug, Args)]
pub struct PageArgs {
    /// An article page's markup, as saved from a browser (or its
    /// `<head>`): verify the work it shows; `-` reads stdin. With --url.
    #[arg(long, value_name = "FILE", requires = "url")]
    pub html: Option<String>,
    /// An article page's address: verify the work it shows, from its
    /// identifiers and --html's markup; --title is then the title the
    /// browser gave the page.
    #[arg(
        long,
        conflicts_with_all = ["text", "authors", "year", "journal", "volume", "page", "ids", "split", "site"]
    )]
    pub url: Option<String>,
    /// When a web page was read (YYYY-MM-DD), for its citation: today by
    /// default. With --url.
    #[arg(long, value_name = "DATE", requires = "url", value_parser = date)]
    pub accessed: Option<aspero_core::PartialDate>,
}

/// A date: `2026-11-16`, `2026-11` or `2026`.
fn date(s: &str) -> Result<aspero_core::PartialDate, String> {
    s.parse()
        .map_err(|e: aspero_core::work::DateError| e.to_string())
}

#[derive(Debug, Args)]
pub struct SearchOptions {
    /// Provider to search (e.g. openalex, crossref).
    #[arg(long)]
    pub source: Option<String>,
    /// Publication years: 2017, 2017..2020, 2017.., ..2020
    #[arg(long)]
    pub year: Option<String>,
    /// Work type as a CSL type, e.g. article-journal, paper-conference, article (preprint).
    #[arg(long = "type")]
    pub work_type: Option<String>,
    /// Only open-access works.
    #[arg(long)]
    pub oa: bool,
    /// An author's name.
    #[arg(long)]
    pub author: Option<String>,
    /// Words of the title.
    #[arg(long)]
    pub title: Option<String>,
    /// Where the work appeared: the journal, or the book for a chapter.
    #[arg(long, visible_alias = "journal")]
    pub container: Option<String>,
    /// The search as a JSON tree of all, any and none, instead of keywords,
    /// --author, --title and --container (see below).
    #[arg(long = "query", id = "tree", value_name = "JSON", conflicts_with_all = ["author", "title", "container"])]
    pub tree: Option<String>,
    /// Order of the hits.
    #[arg(long, value_enum, default_value_t = SortBy::Relevance)]
    pub sort: SortBy,
    /// Only works the provider added on or after this day, whenever
    /// published: for watching a search (see below).
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub since: Option<String>,
    /// Results per page.
    #[arg(long, default_value_t = 10)]
    pub limit: u32,
    /// Continue from a previous page's `next_cursor`, with the same
    /// `--source` (the printed `next page` command does both).
    #[arg(long)]
    pub cursor: Option<String>,
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("aspero").chain(args.iter().copied()))
    }

    #[test]
    fn csl_json_is_an_export_format() {
        let cli = parse(&["lookup", "--format", "csl-json", "10.1038/nature14539"]).unwrap();
        assert_eq!(cli.global.format, Format::CslJson);
        assert!(Format::CslJson.is_export() && !Format::CslJson.is_human());
    }

    #[test]
    fn a_page_is_its_address_markup_and_title() {
        let cli = parse(&[
            "verify",
            "--html",
            "-",
            "--url",
            "https://x.org/a",
            "--title",
            "T",
        ])
        .unwrap();
        let Command::Verify { claim, page, .. } = cli.command else {
            panic!("not verify");
        };
        assert_eq!(page.html.as_deref(), Some("-"));
        assert_eq!(page.url.as_deref(), Some("https://x.org/a"));
        assert_eq!(claim.title.as_deref(), Some("T"));
        // The markup needs its address; the address takes no other fields.
        assert!(parse(&["verify", "--html", "page.html"]).is_err());
        assert!(parse(&["verify", "--url", "https://x.org/a", "--author", "A"]).is_err());
        assert!(parse(&["verify", "--url", "https://x.org/a", "some text"]).is_err());
        assert!(parse(&["verify", "--url", "https://x.org/a"]).is_ok());
    }

    #[test]
    fn fresh_is_global_and_off_by_default() {
        let claim = "LeCun Y. Deep learning. 2015";
        assert!(!parse(&["verify", claim]).unwrap().global.fresh);
        assert!(parse(&["--fresh", "verify", claim]).unwrap().global.fresh);
        let after = parse(&["lookup", "10.1038/nature14539", "--fresh"]).unwrap();
        assert!(after.global.fresh && !after.global.no_cache);
    }

    #[test]
    fn the_openalex_cap_is_an_amount() {
        let cli = parse(&["--openalex-cap-usd", "0.5", "search", "x"]).unwrap();
        assert_eq!(cli.global.openalex_cap_usd, Some(0.5));
        let after = parse(&["search", "x", "--openalex-cap-usd", "0"]).unwrap();
        assert_eq!(after.global.openalex_cap_usd, Some(0.0));
        // The old name still works.
        let old = parse(&["--openalex-cap", "0.25", "search", "x"]).unwrap();
        assert_eq!(old.global.openalex_cap_usd, Some(0.25));
        for bad in ["-1", "half", "inf"] {
            let error = parse(&["--openalex-cap-usd", bad, "search", "x"]).expect_err(bad);
            assert_eq!(error.exit_code(), 2);
        }
    }

    #[test]
    fn the_credit_cap_is_an_amount_and_unset_by_default() {
        let unset = parse(&["search", "x"]).unwrap();
        if std::env::var_os("ASPERO_OPENALEX_CREDIT_CAP_USD").is_none() {
            assert_eq!(unset.global.openalex_credit_cap_usd, None);
        }
        let cli = parse(&["--openalex-credit-cap-usd", "1.5", "search", "x"]).unwrap();
        assert_eq!(cli.global.openalex_credit_cap_usd, Some(1.5));
        let off = parse(&["search", "x", "--openalex-credit-cap-usd", "0"]).unwrap();
        assert_eq!(off.global.openalex_credit_cap_usd, Some(0.0));
        for bad in ["-1", "unlimited", "inf"] {
            let error = parse(&["--openalex-credit-cap-usd", bad, "search", "x"]).expect_err(bad);
            assert_eq!(error.exit_code(), 2);
        }
    }

    #[test]
    fn the_old_cap_variable_is_read_when_the_new_name_is_not_set() {
        assert_eq!(or_old_cap(None, None), Ok(None));
        assert_eq!(or_old_cap(None, Some("0.5")), Ok(Some(0.5)));
        assert_eq!(or_old_cap(None, Some(" ")), Ok(None));
        // The new name wins, even over an old value that isn't an amount.
        assert_eq!(or_old_cap(Some(0.25), Some("0.5")), Ok(Some(0.25)));
        assert_eq!(or_old_cap(Some(0.25), Some("half")), Ok(Some(0.25)));
        let error = or_old_cap(None, Some("half")).unwrap_err();
        assert!(error.starts_with("ASPERO_OPENALEX_CAP: "), "{error}");
    }

    #[test]
    fn sources_turned_off_are_a_list() {
        let cli = parse(&["--without", "europepmc,openlibrary", "verify", "x"]).unwrap();
        assert_eq!(cli.global.without, ["europepmc", "openlibrary"]);
        let repeated = parse(&["verify", "x", "--without", "doi", "--without", "crossref"]);
        assert_eq!(repeated.unwrap().global.without, ["doi", "crossref"]);
    }

    #[test]
    fn cache_trust_and_size_are_settings() {
        let defaults = parse(&["verify", "x"]).unwrap().global;
        assert_eq!(
            defaults.cache_policy(),
            aspero_engine::CachePolicy::default()
        );
        assert_eq!(defaults.cache_max_bytes(), None);
        let set = parse(&[
            "--cache-found-days",
            "3",
            "--cache-not-found-days",
            "0",
            "--cache-max-mb",
            "200",
            "verify",
            "x",
        ])
        .unwrap()
        .global;
        assert_eq!(set.cache_policy().records.as_secs(), 3 * 86_400);
        assert_eq!(set.cache_policy().misses.as_secs(), 0);
        assert_eq!(set.cache_max_bytes(), Some(200_000_000));
        let zero = parse(&["--cache-max-mb", "0", "verify", "x"]).expect_err("0 MB");
        assert_eq!(zero.exit_code(), 2);
    }

    #[test]
    fn fresh_with_no_cache_is_a_usage_error() {
        let error = parse(&["--fresh", "--no-cache", "lookup", "10.1038/nature14539"])
            .expect_err("conflicting flags");
        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
        assert_eq!(error.exit_code(), 2, "usage, as the exit codes say");
    }
}
