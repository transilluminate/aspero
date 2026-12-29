# Embedding aspero

## The crates

The CLI is a thin adapter over `aspero-engine`, with its JSON shapes in
`aspero-json`. Each source is a separate crate behind a feature, and the
MCP server is `aspero-mcp`. [DESIGN.md](../DESIGN.md) covers the
architecture, the scoring rules, the providers' quirks and the plans.

## Apps: the FFI

Apps use `aspero-ffi`: Swift bindings and an `.xcframework` attached to
each release (`just xcframework` builds them). Each release also attaches
the contract files an app can pin: `aspero_ffi.swift`, `tools.json`,
`stored-v1.jsonl` and `diagnostics-v2.jsonl` (committed in `contracts/`).

The FFI's `dependencies()` and `thirdPartyNotices()` give an app the same
licence information as `aspero licences`.

The library has a SQLite of its own, which an app can't see: one using
SQLite links the system's (`-lsqlite3`, or as GRDB does).

**Swift 6.** The bindings UniFFI 0.32 generates (`aspero_ffi.swift`)
don't yet compile in Swift 6 language mode: its support for async foreign
traits (`McpHost`, `McpHoldings`) passes non-`Sendable` closures to a
`Task`. Compile that file's target in Swift 5 mode (in SwiftPM,
`swiftSettings: [.swiftLanguageMode(.v5)]`). Code using it can stay in
Swift 6.

## An MCP server inside an app

An app that embeds aspero (the FFI's `McpServer`) can serve aspero's
tools, and its own, over Streamable HTTP on
`http://127.0.0.1:<port>/mcp` (default port 23130), to agents holding a
bearer key the app minted:

```sh
claude mcp add --transport http aspero http://127.0.0.1:23130/mcp \
  --header "Authorization: Bearer <token>"
```

- **Only loopback, only with a key, never from a browser.** aspero keeps
  the key's SHA-256, never the token.
- **Scopes.** Each key has scopes: `sources` for aspero's own tools, and
  for the app's tools the scopes the app declares (reading or adding to
  its history, say).
- **Budgets.** Each key has a daily budget, and each session its own.
- **Sessions.** A key may have so many open at once (16, unless the app
  says). Past that, the one it has left idle longest ends for the new one;
  with none idle for 30 seconds, the new one is refused. The app hears of
  either.
- **Events.** The app hears of every tool call as it happens.
