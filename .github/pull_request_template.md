## What changes

<!-- Describe the change and why it is needed. Keep separate changes in separate pull requests. -->

## Related issue

<!-- Use "Closes #123" if this resolves an issue. Connector changes require prior agreement. -->

## Verification

<!-- List the commands you ran and their actual results, including the operating system. Say what you did not verify. NOMO is verified locally. -->

Relevant commands from the repository root (Node.js 24+, pnpm 10; install with `pnpm install --frozen-lockfile`):

- `pnpm run check`: full local verification
- `pnpm run typecheck`: TypeScript checks
- `pnpm run build`: deployable artifacts
- `pnpm tui:rs`: build the Rust terminal
- `pnpm test:tui`: TypeScript terminal tests
- `pnpm apple:companion:test` and `pnpm apple:design:test`: Swift tests on macOS

See [docs/TESTING.md](https://github.com/Dawe583/nomo/blob/main/docs/TESTING.md) for package-specific tests.

## Screenshots or recordings

<!-- Optional: for visible changes, attach a screenshot or recording containing no sensitive data. -->

## Checklist

- [ ] I read [CONTRIBUTING.md](https://github.com/Dawe583/nomo/blob/main/CONTRIBUTING.md) and followed the [Code of Conduct](https://github.com/Dawe583/nomo/blob/main/CODE_OF_CONDUCT.md).
- [ ] Every commit is signed off with `git commit -s` (Developer Certificate of Origin 1.1).
- [ ] I ran the relevant checks locally and recorded the actual results above, or explained why a documentation-only change does not need them.
- [ ] I added or updated tests for behavior changes, or marked this as not applicable.
- [ ] I updated the relevant documentation for user-facing changes, or none was needed.
- [ ] The change preserves approval holds and the fail-closed behavior, and does not introduce a second ledger or registry.
- [ ] Registry entries include declared preconditions and checkable sources, and connector changes were agreed in advance, or these do not apply.
- [ ] The change adds no new dependency, and `@nomo/verifier` remains dependency-free.
- [ ] The change respects the license boundaries between the Apache 2.0 core and the separate licenses in `apps/control-plane`, `cloud` and `paid`.
- [ ] The diff, logs and screenshots contain no credentials, tokens, private prompts or personal data. Security vulnerabilities were reported privately as described in [SECURITY.md](https://github.com/Dawe583/nomo/blob/main/SECURITY.md).

If a checklist item does not apply, say so in the description.
