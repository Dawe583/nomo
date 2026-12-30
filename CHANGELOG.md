# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Dates use Europe/Prague time. The detailed notes from the previous changelog are
preserved in [the changelog at 7354a2ef](https://github.com/Dawe583/nomo/blob/7354a2efff4624bbcfb608f78c454286b6ec7750/CHANGELOG.md).

## [Unreleased]

Planned for 1.0.2. This release has not been cut and requires David's explicit
approval. The published 1.0.1 release remains unchanged.

### Added

- Planned prebuilt terminal client packages for macOS, Linux, and Windows, including static musl builds for Linux alongside the default GNU builds, with installers and a draft Homebrew formula. Release verification is planned with minisign signatures and optional GitHub artifact attestations.
- Added searchable choice menus, icon sets, and unified navigation for reviewing local projects, sessions, activity history, and usage in the terminal client. (7ce0f17d, 396184ce, f7070d0a, 456b7b41)
- Added terminal views for verification summaries, ledger chains, and ledger evidence. (683aa0e1)
- Added review of managed changes by hunk, with feedback composed from timeline and project differences. (cd31ddde)
- Added six harness preset levels, accessible through the workbench, web settings, and the terminal `/preset` command, plus saved terminal themes and the OMP and Prime color palettes. (4fbd1d79, 4a86e25a)
- Added a local MCP OAuth authorization server slice with authorization code and PKCE, and RFC 7009 token revocation. The full MCP OAuth milestone remains incomplete. (57548e3e, 507d23c2)
- Added bounded project copies to help local models locate edit targets. (157f9243)

### Changed

- The Rust terminal client uses the full body width for the chat transcript, opens chat ready for typing, and uses consistent rounded workspace panels. (4a86e25a, 42709c8d)
- Diff approvals are bound to the reviewed edits, and profile selection is validated. (594547f3)

### Fixed

- Pointed OAuth callbacks, public site links, and control-plane settings at the canonical NOMO web origin. (271032f8, 7338e86f, c0b9ca9c)
- Restored draft geometry and panel bounds in the terminal client. (7f786f7a)

## [1.0.1] - 2026-12-20

The first tagged NOMO release. There is no `v1.0.0` tag. This release was
published as source, without downloadable release assets, based on local
verification. See the [1.0.1 release notes](docs/RELEASE-NOTES-1.0.1.md).
Unless noted otherwise, the following changes are relative to desktop beta 4.

### Added

- Added per-agent policy rules with a deny-by-default loader and explicit confirmation before connecting MCP connectors. (09db9c0d, 9a7f6b00)
- Added PostgreSQL and Git recovery capabilities, including undoing a pushed Git commit through an append-only recovery branch. (f2091972, 39d3c48d, d667d2b9)
- Added a standalone verifier for checking signed ledgers offline. (cdaccfa7)
- Added a source installer that installs the command-line interface, then named VOID. (c36cbf47)
- Added the native Rust terminal client with approval, session, ledger, memory, undo, and recovery views. (be49a89a, 217918f8, 96a83477, bd9d2d16)
- Added harness evaluation and promotion checks, including signed evaluation comparisons and rollback after regressions. (3ed6bc5b, 3cea6643, 30c78ab9)
- Added optional RFC 9728 protected-resource metadata to the local MCP HTTP endpoint. (fd642e22)
- Added a retrieval prefilter in the workbench with a TypeScript fallback. (48d3824e)

### Changed

- Made the Rust terminal client the default for interactive `nomo tui`. (77847bba)
- Changed documentation, package metadata, installer, and site links to use the `Dawe583/nomo` repository. (eeac657d, 46365363)
- Changed active demo and GUI paths to stop using GLM models by default, and rejected retired and GLM-family models consistently. (7375f633)
- Replaced public links to unavailable desktop beta installers with links to the releases page and terminal setup information.
- Restricted ledger file permissions to the owner. (5065fbf1, 3c894ea2)

### Deprecated

- Deprecated the TypeScript interactive terminal frontend, still available explicitly with `--frontend ts`. (77847bba)

### Removed

- Removed the NOMO desktop application as development focused on the terminal interface. (21fd559f)
- Removed the retired GLM master prompt and GLM agent roster. (f5ceeca7)

### Security

- Prevented the cloud signing key from being used to verify its own ledger, and pinned the key used for ledger verification. (92b6cec3, a14a15f8)
- Masked the entire Authorization field in native terminal tool previews. (1f0188b2)

## [desktop-v0.1.0-beta.4] - 2026-09-14

Historical VOID desktop prerelease.

### Added

- Added searchable slash commands and a guarded tool catalogue to the shared interface. (28be95fb)
- Added Windows x64 desktop packaging and installer verification. The Windows preview was unsigned. (ee8d072f, 7eb6e38d)
- Added a live terminal workspace with a signed ledger, guarded controls, and searchable history. (3377d785, 39943c10)
- Added a desktop download page. (ba78cba8)

### Changed

- Made English the default terminal interface language and adjusted mobile navigation. (62f2dea0, bf407da9)
- Sealed macOS desktop beta bundles with an ad-hoc signature. (7a83bde8)

### Security

- Redacted credentials echoed in graphical interface tool metadata. (b328082c)

## [desktop-v0.1.0-beta.3] - 2026-09-13

Historical VOID desktop prerelease.

### Added

- Added an isolated public web demo without access to private workspaces, and cooperative recovery for file writes and deletions through the managed CLI and MCP path. (2f87a34c)
- Added a consistent set of graphical controls, a mobile options sheet, accessible dialog titles, and deferred page loading.

### Fixed

- Repaired mobile controls and improved how the demo reports and clears provider errors. (07576729, c676848a, 4ca228ec, 44478cd8)

## [desktop-v0.1.0-beta.2] - 2026-09-12

Historical VOID desktop prerelease.

### Added

- Added explicit import of supported API-key profiles from OpenCode and Prime into encrypted local storage. OAuth sessions and executable configuration expressions are not copied. (b9693009)

### Fixed

- Selecting a different provider now selects an available model instead of retaining an unavailable one.

## [desktop-v0.1.0-beta.1] - 2026-09-12

First VOID desktop prerelease, following the initial repository history from July and September 2026.

### Added

- Added policy classification, approval holds, and a registry of reversible agent actions. (5d878b52)
- Added an append-only signed ledger, proxy integration, and ledger verification. (1107eecb, cb5b0626, a6150688)
- Added PostgreSQL and S3 connectors, the control plane, and web and agent workspaces. (662cbe62, b7c1b919, 400bdf08, e3011620)
- Published the first Apple Silicon desktop beta for macOS 13.5 or later, bundling the web workbench and a local Node runtime. The beta was not Apple-notarized. (d75045ee)

[Unreleased]: https://github.com/Dawe583/nomo/compare/v1.0.1...HEAD
[1.0.1]: https://github.com/Dawe583/nomo/compare/desktop-v0.1.0-beta.4...v1.0.1
[desktop-v0.1.0-beta.4]: https://github.com/Dawe583/nomo/compare/desktop-v0.1.0-beta.3...desktop-v0.1.0-beta.4
[desktop-v0.1.0-beta.3]: https://github.com/Dawe583/nomo/compare/desktop-v0.1.0-beta.2...desktop-v0.1.0-beta.3
[desktop-v0.1.0-beta.2]: https://github.com/Dawe583/nomo/compare/desktop-v0.1.0-beta.1...desktop-v0.1.0-beta.2
[desktop-v0.1.0-beta.1]: https://github.com/Dawe583/nomo/releases/tag/desktop-v0.1.0-beta.1
