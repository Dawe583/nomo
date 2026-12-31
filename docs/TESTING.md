# NOMO testing

This repository uses Node's built in test runner only. Tests import from `node:test` and `node:assert/strict`. Do not add test dependencies and do not use loose `node:assert`.

## The gate

From the repository root:

```sh
pnpm run check
```

It runs the typecheck and every test suite, the same as `pnpm test`. Node 24 or
newer is required.

## One package

Each package has `test` and `typecheck` scripts. `node --test` finds every test
file in the package, so no file list has to be kept up to date:

```sh
pnpm --filter @nomo/policy test
pnpm --filter @nomo/policy typecheck
```

The names are `@nomo/registry`, `@nomo/ledger`, `@nomo/proxy`, `@nomo/policy`,
`@nomo/connectors` and `@nomo/cli`, among others. `pnpm run typecheck` checks
the whole workspace.

## Moment script

Run:

```sh
node scripts/src/moment.mjs
```

The script loads `policy/default.yaml`, classifies a sample `postgres.row.delete` as `r1`, and expects policy to hold the call. It creates one hold, renders the queue, cancels it through the CLI channel with `n`, confirms the row count is unchanged, and prints the message an agent would receive.

## Classify fixture

Run:

```sh
node packages/cli/bin/nomo.mjs classify --transcript fixtures/session.jsonl --facts fixtures/facts.json
```

This reads the fixture transcript and declared facts, then prints call counts by class and the unclassified rate.

## Adding a test

1. Put the test beside the code it covers as `*.test.ts`.
2. Import `test` from `node:test`.
3. Import assertions from `node:assert/strict` only.
4. Use explicit `.ts` extensions for relative imports.
5. Use `import type` for type only imports.
6. Do not skip tests to make a package pass.
7. Make sure the file defines at least one real test.

Example:

```ts
import assert from "node:assert/strict";
import test from "node:test";

import { findConnector } from "./index.ts";

test("unknown connector ids return undefined", () => {
  assert.equal(findConnector([], "missing"), undefined);
});
```
