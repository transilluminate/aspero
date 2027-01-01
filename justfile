# aspero tasks. `just` lists them.

[private]
default:
    @just --list

# Format check, navigability gates, lints and tests, as CI runs them.
check:
    cargo fmt --all --check
    python3 scripts/test_rust_source.py
    scripts/file-sizes.py
    scripts/event-names.py
    scripts/doc-paths.py
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    cargo test --workspace --all-features
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps -q
    cargo check -p aspero-engine --no-default-features
    cargo check -p aspero-engine --no-default-features --features crossref
    cargo clippy -p aspero-wasm --target wasm32-unknown-unknown -- -D warnings

# Run CI's quick gates (formatting, navigability) before each commit, and
# its docs build before each push.
hooks:
    git config core.hooksPath .githooks

# Format, and apply clippy's suggested fixes.
fix:
    cargo fmt --all
    cargo clippy --workspace --all-targets --all-features --fix --allow-dirty -- -D warnings

# Verify the known-answer citations live (ASPERO_MAILTO; OPENALEX_API_KEY optional).
bench:
    cargo run -q -p aspero-engine --example verify_bench -- bench/citations.jsonl

# Entries, statuses, size and recorded cost per host of the HTTP tapes
# (the bench's and red team's, or those named); scripts/tape.py also
# exports and merges them.
tape-stats *tapes:
    scripts/tape.py stats {{tapes}}

# Throughput of `scan` on generated documents, or the cases matching a filter.
scan-bench filter="":
    cargo bench -q -p aspero-core --bench scan -- {{filter}}

# Re-record a provider's fixtures, or just one: `just record europepmc lookup_nbk`.
record provider name="":
    ONLY={{name}} scripts/record-{{provider}}.sh

# Fuzz a target (fuzz/README.md) for some seconds, default 600; needs nightly
# and cargo-fuzz: `just fuzz webpage 1800 -jobs=4 -workers=4`.
fuzz target seconds="600" *args:
    scripts/fuzz.sh {{target}} {{seconds}} {{args}}

# The wasm32-unknown-unknown target and wasm-bindgen-cli at the crate's
# version are needed; wasm-opt (Binaryen) is used if present, at -O1: on
# 2026-12-03 it cut the download (gzip 918 -> 904 KB), while -O2, -O3, -Os
# and -Oz made the file smaller but its download bigger (gzip ~950 KB).
# Build the browser package (crates/wasm) into web/try/pkg/
wasm:
    #!/usr/bin/env bash
    set -euo pipefail
    want=$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"$/\1/p')
    have=$(wasm-bindgen --version 2>/dev/null | cut -d' ' -f2 || true)
    if [ "$have" != "$want" ]; then
        echo "wasm-bindgen-cli $want is needed (found: ${have:-none}): cargo install wasm-bindgen-cli --version $want" >&2
        exit 1
    fi
    cargo build -p aspero-wasm --profile wasm --target wasm32-unknown-unknown
    rm -rf web/try/pkg
    wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section \
        --out-dir web/try/pkg target/wasm32-unknown-unknown/wasm/aspero_wasm.wasm
    if command -v wasm-opt >/dev/null; then
        wasm-opt -O1 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
            --enable-mutable-globals --enable-reference-types --enable-multivalue \
            web/try/pkg/aspero_wasm_bg.wasm -o web/try/pkg/aspero_wasm_bg.wasm
    fi
    ls -l web/try/pkg/aspero_wasm_bg.wasm

# Serve the try-it page (web/try/, after `just wasm`) at http://localhost:<port>.
try port="8000":
    python3 -m http.server {{port}} --bind 127.0.0.1 --directory web/try

# Write the FFI's and CLI's third-party notices (crates/{ffi,cli}/notices);
# `just notices --check` fails if they're out of date.
# Remake the README's pictures (docs/img/) from real runs, before a release
shots *names:
    scripts/readme-shots.py {{names}}

notices *args:
    cargo run -q -p notices-gen -- {{args}}

# Checks plus a crates.io dry run, after bumping the version (and running
# `just notices`): everything a release needs short of publishing.
release-check: check
    cargo run -q -p notices-gen -- --check
    cargo publish --workspace --dry-run --allow-dirty

# Build the macOS app framework and Swift bindings (needs Xcode).
xcframework:
    scripts/xcframework.sh
