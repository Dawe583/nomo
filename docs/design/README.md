# NOMO Design Direction & Handoff

Canonical design direction for NOMO web surfaces (`apps/landing` and `apps/control-plane/ui`).
All colour values derive directly from `docs/design-tokens.json` (WCAG 2.1 AA contrast verified).

## 1. Colour Palette (Light & Dark)

| Role | CSS Variable | Light | Dark | Usage |
|---|---|---|---|---|
| Canvas | `--background` | `#ffffff` | `#000000` | Page background |
| Surface | `--secondary` / `--muted` | `#f2f2f7` | `#1c1c1e` | Cards, sidebars, subtle bands |
| Raised | `--popover` / `--accent` | `#ffffff` | `#2c2c2e` | Popovers, active hover states |
| Text | `--foreground` | `#1c1c1e` | `#f5f5f7` | Primary copy and headings |
| Muted | `--muted-foreground` | `#6b6b73` | `#a0a0a8` | Secondary labels, timestamps |
| Separator | `--border` | `#c6c6c7` | `#38383a` | 1px hairlines, table rules |
| Accent | `--primary` / `--ring` | `#0040dd` | `#0a84ff` | Primary CTAs, focus rings |
| On Accent | `--primary-foreground` | `#ffffff` | `#000000` | Text on primary buttons |
| Good | `--good` | `#1a7733` | `#30d158` | `ALLOW`, `R0`, verified chain, clean replay |
| Warning | `--warning` | `#a63d0c` | `#ee985e` | `R2`, `observe` posture, caution alerts |
| Danger | `--destructive` | `#d70015` | `#ff453a` | `DENY`, `R3`, drift refusal |
| Brand Coral | `--brand-coral` | `#ff705e` | `#ff705e` | `HOLD` badge, brand mark accent, section eyebrows |
| Brand Teal | `--brand-teal` | `#00a9bd` | `#00a9bd` | `R1` badge, brand mark accent, cryptographic digests |

## 2. Typography Scale

- **Display / Editorial headings:** `Instrument Serif` (400 regular & italic). Used for hero H1 (`48px` to `68px`, line-height `1.03`, tight tracking) and section H2 (`30px` to `48px`).
- **UI & Body copy:** `Inter` (400, 500, 600, 700). Body text `14px` to `16px` (`leading-relaxed`); compact dashboard cells `12px` to `14px`.
- **Technical & Cryptographic data:** `JetBrains Mono` (400, 500, 600). Used for `R0` to `R3` tags, SHA-256 hashes, Ed25519 signatures, policy digests, SQL/JSON payloads, CLI commands, and ledger sequence numbers.

## 3. Spacing Rhythm & Layout

- Follow the 4pt rhythm from `docs/design-tokens.json`: `4, 8, 12, 16, 24, 32` (`gap-1` through `gap-8`).
- Prefer `flex` / `grid` with `gap-*` instead of `space-y-*` or `space-x-*`.
- Landing sections use `py-20 sm:py-24` inside `max-w-6xl mx-auto px-4 sm:px-6`.
- Dashboard panels use `p-5` card padding and `1px` `border-border` hairlines rather than heavy drop shadows.

## 4. Status Badges: Risk Levels (R0 to R3) & Decisions

Use monospace bordered pill/tag badges (`px-2 py-0.5 text-xs font-mono font-medium rounded-md border`):

- **Risk levels (reversibility classes):**
  - `R0` (Fully reversible): `border-good/40 bg-good/15 text-good`
  - `R1` (Reversible with before-image): `border-brand-teal/40 bg-brand-teal/15 text-brand-teal`
  - `R2` (Mitigable only): `border-warning/40 bg-warning/15 text-warning`
  - `R3` (Irreversible): `border-destructive/40 bg-destructive/15 text-destructive`
- **Policy decisions & approvals:**
  - `ALLOW` / `APPROVED`: `border-good/30 bg-good/15 text-good`
  - `HOLD` / `PENDING`: `border-brand-coral/35 bg-brand-coral/15 text-brand-coral`
  - `DENY` / `DENIED`: `border-destructive/30 bg-destructive/15 text-destructive`

## 5. Data-Dense Table & Inspector Patterns (for Control Plane UI)

- **Ledger table:** Monospace sequence column (`#148`), stacked tool + truncated target cell (`max-w-[230px] truncate`), compact `R0` to `R3` and verdict badges, blast radius, and right-aligned or compact local timestamp.
- **Row selection:** Highlight active row with `data-state="selected"` (`bg-muted`) and pair with a 4-column side inspector (on `xl`) displaying `prevHash`, `bodyDigest`, `policyDigest`, `ed25519Sig`, formatted JSON arguments, and a copyable offline verifier command.
- **Approval hold cards:** Always show `operationDigest`, `policyDigest`, `scope`, expiry countdown, blast radius, and distinct Approve (`bg-good`) vs Deny (`bg-destructive`) actions.
- **Replay cards:** Side-by-side captured before-image vs post-write state; disable replay action when drift is detected and display an explicit `DRIFT REFUSED` destructive badge.

## 6. Accessibility & Motion

- All light/dark pairs satisfy WCAG 2.1 AA (4.5:1 body text, 3:1 large text and UI boundaries).
- Visible focus rings using `--ring` (`focus-visible:ring-2 focus-visible:ring-ring`).
- Respect `prefers-reduced-motion: reduce` by collapsing transitions and animations to `0.01ms`.
- Provide a skip-to-content link, semantic landmarks (`header`, `nav`, `main`, `footer`), and accessible `aria-label` / `aria-selected` attributes on icon buttons and tabs.
