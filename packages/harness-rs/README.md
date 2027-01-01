# Harness retrieval screen

The Workbench builds a prompt from verified entries. `harness-ranking.ts`
uses this small Rust kernel to skip terms that cannot match any lowered
title, content or identifier. If a term occurs, every four UTF-16 code units
of its prefix must occur. A single missing window proves absence. Collisions
only keep extra candidates for the original exact substring checks.

This is not a Rust rewrite of the Workbench. Node still owns the CLI, session
lifecycle, protocol server, approvals, signed ledger, Unicode conversion,
ranking and prompt rendering. No process or network calls are added. The
Rust TUI is a separate client.

The bridge compiles lazily and keeps one Wasm instance per immutable cached
corpus, not per term. The module has zero imports, an 8 KiB bit table in one
fixed 64 KiB page and no text buffer. New text means a new corpus. Small
queries, dense samples, corpora over 65,536 code units, or runtimes refusing
the module go through the ordinary TypeScript route. Terms under four code
units always survive; very long ones use at most the first 32 for screening.
Node's built-in TypeScript source loader may itself require WebAssembly;
the fallback covers the screen, not an unavailable source loader.

## Reproduce the inline module

From the repository root with the wasm32-unknown-unknown target available.
The reference build uses Debian rustc and libstd-rust-dev-wasm32
`1.99.1+dfsg1-1~bpo13+1` and wasm-ld 22.1.8. No Cargo dependencies or installer.
The base64 in the TypeScript file is only the following compiler output, so
the bundled CLI requires neither a separate binary nor a filesystem lookup.

```sh
out="$(mktemp -d)"
rustc --edition=2021 --target wasm32-unknown-unknown --crate-type cdylib \
  -C linker=wasm-ld -C opt-level=s -C panic=abort -C strip=symbols \
  -C link-arg=-zstack-size=0 -C link-arg=--initial-memory=65536 \
  -C link-arg=--max-memory=65536 packages/harness-rs/screen.rs -o "$out/screen.wasm"
node --input-type=module - "$out/screen.wasm" <<'JS'
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
const bytes = readFileSync(process.argv[2]);
const bridge = readFileSync("packages/workbench/src/harness-query-screen.ts", "utf8");
assert.equal(bytes.toString("base64"), bridge.match(/const WASM = "([^"]+)"/)[1]);
const module = new WebAssembly.Module(bytes);
assert.deepEqual(WebAssembly.Module.imports(module), []);
const { memory } = new WebAssembly.Instance(module).exports;
assert.equal(memory.buffer.byteLength, 65536);
assert.throws(() => memory.grow(1), RangeError);
console.log(bytes.length, createHash("sha256").update(bytes).digest("hex"));
JS
rustc --edition=2021 --test packages/harness-rs/screen.rs -o "$out/screen-test"
"$out/screen-test"
node --test packages/workbench/src/harness-query-screen.test.ts
```

Reference: 207 bytes, SHA-256
`750a0a983f36af54edb8c4cb0695e62b40a5cb0d4eceac3b532dd07258fb9bfb`.
Different compilers can emit different bytes. Review changes in source,
rebuild, compare and rerun the parity tests before changing the inline payload.
