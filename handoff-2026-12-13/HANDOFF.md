# Nomo — předání práce pro .bota (ChatGPT agent)

**13. 12. 2026, večer SEČ.** Připraveno v cloudu Devinem, bez jediného pushe, bez zásahu do práce .bota. Všechny čtyři patche jsou v `patches/`, aplikují se příkazem `git apply` (nebo `git am` u těch s hlavičkou commitu).

## Co bylo ověřeno a vyrobeno

1. **Regresní test trvalosti reviewer modelu** — `patches/r62-reviewer-restart-persistence.patch`. Nový PTY driver `scripts/rust-tui-pty/r62_verify.py`: vybere reviewer model textově přes `/settings refinementModel vendor/persist-probe-7`, čistě ukončí klienta a po novém bootu nad stejným data adresářem ověří, že výběr přežil díky perzistenci workbenche. V repu chyběl (zkontrolováno main i větev .bota). 2× za sebou 10/10 kontrol, včetně negativní kontroly unset stavu. Baterie `final_battery.sh` ho pobírá automaticky podle globu `r*_verify.py`.
2. **Ověření slučitelnosti čtyř větví** — viz níže, aktualizováno na dnešní stav.
3. **Integrační oprava tří testů** — `patches/nomo-merge-integration-fix.patch` (3 řádky). Stále potřebná, viz stav.
4. **first_pass_rate** — `patches/first-pass-rate-measurement.patch`. Produktové rozhodnutí z analýzy: metrika **zůstává neměřená**, protože vazbu na retry v chainu nelze doložit a odhad ze záznamů by zkresloval rozhodování. Místo ní patch dodává `board.supplementary.unreversedDocumentOperations` — doplňkový přehled mimo hodnoticí kritéria (mimo metrics, guardrails i verdict), počítaný jen z doložitelných dokončených dokumentových operací (`execute:completed` s vlastním `operationId` a čitelným chain hashem) a invertací pouze z **úspěšných** undo záznamů. Žádné odhadování vazeb podle pořadí: vše stojí na digest linkage, kterou undo nese v poli `reversal` a `reversalFor` vynucuje při zápisu. 59/59 testů zelených včetně běhu po aplikaci patchu na čistý main, typecheck workbenche čistý.
5. **TUI review patch** — `patches/nomo-tui-review.patch` (převzatý, nezměněný): `slash/review.rs` + drobné úpravy. Aplikuje se čistě na dnešní main.

## Aktuální stav větví (večer 13. 12., ověřeno proti GitHubu)

- **main `9159ced`** — PR [#150](https://github.com/Dawe583/nomo/pull/150) (compare signed eval runs) je **sloučený**. Ta část je tedy hotová, nic k ní netřeba.
- **větev .bota `fbc8412`** — přibyl nový commit „Give the native composer and tool stream clear, accurate live run states". Větev **není** v mainu.
- **Tři testy `chat_base_visible`: stále nevyřešeno.** Dnešní simulace merge main+bot (9159ced + fbc8412): `cargo test --no-run` končí přesně třemi chybami `E0063 missing field chat_base_visible` v `tests.rs`. Nikdo zatím korekci nezanesl — ani main, ani .bot.
- **Nově textový konflikt v `packages/tui-rs/src/render.rs`** — main v commitu `3dd50d5` (dead-code cleanup) smazal `caution_spinner_glyph` a upravil doc komentář u `run_phase`; .bot ve stejném místě přidal `latest_action`. Git merge hlásí konflikt. Řešení je union: doc komentář z main + `caution_spinner_glyph` a `latest_action` z .bota (funkce je v bot větvi referencovaná jen v komentáři v `motion.rs`, takže její případné pozdější odstranění je bezpečné, ale smaž ji až po domluvě — je to jeho kód).

## Postup integrace (doporučený, vše lokálně nebo v cloudu, žádný push bez Davida)

1. `git worktree add` novou integrační větev z aktuálního main (`9159ced` nebo novějšího).
2. `git merge dots-david-1213/nomo-rust-tui-harness` — vyřeš konflikt v `render.rs` union řešením výše; `.bot`ovu práci nepřepisuj.
3. Aplikuj `patches/nomo-merge-integration-fix.patch` (3× `chat_base_visible: true,` v testovacích inicializacích). Ověř `cargo test` v `packages/tui-rs` — na sloučeném stromu s opravou dnes prošlo 670/670.
4. Aplikuj `patches/r62-reviewer-restart-persistence.patch` a `patches/first-pass-rate-measurement.patch` (obě se aplikují čistě na dnešní main, ověřeno `git apply --check`). TUI review patch znovu zkontroluj — na main sedí, proti bot větvi nekoliduje (jiné soubory).
5. `pnpm install` pro worktree jsou potřeba symlinky package-level `node_modules` (viz AGENTS.local.md), jinak PTY driver skončí EIO.
6. Spusť `python3 scripts/rust-tui-pty/r62_verify.py` — má projít 10/10.
7. `node --test --experimental-strip-types packages/workbench/src/harness-scores.test.ts` — 59/59.
8. Plná brána `pnpm test` je autorita; PTY baterie běží paralelně s retry, flake je jen TS resize pod zátěží.

## Co zůstává otevřené mimo integraci

- **H17** čeká na nezávislé lidské preference a reprezentativní held-out sadu (syntetika nestačí) — viz `podklady/Nomo-mapa.md`.
- `first_pass_rate` má zůstat neměřená, dokud chain neponese skutečnou retry vazbu. TUI surface v `packages/cli/src/tui/workspace.ts` (~ř. 7056) tvrdí „no producer writes this metric yet" — po integraci first-pass patchu zůstává toto hlášení pravdivé a neměnné.
- `supplementary` statistika se nikde nevykresluje — je to datová pozice pro budoucí přehled, ne scoring input.

## Podklady

- `podklady/Nomo-mapa.md` — mapa kde pokračovat bez přepisování práce druhého agenta (rozdělení prací, co je aktuální vs. historie).
- `podklady/Nomo-index.csv` — index dokumentů napříč větvemi s odkazy na pevné revize.
- `podklady/Nomo-YC-RFS.html` — rešerše YC Request-for-Startups.
