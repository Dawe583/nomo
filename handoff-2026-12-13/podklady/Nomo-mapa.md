# Nomo | Kde pokračovat bez přepisování práce druhého agenta

**13. 12. 2026, 17:20 SEČ.** [main 4445ad2d](https://github.com/Dawe583/nomo/commit/4445ad2d95431d3834a18430e60b789d93deb7fc) a [dots-david-1213/nomo-rust-tui-harness 888f7ef9](https://github.com/Dawe583/nomo/commit/888f7ef9698198b136273027775ebead8dee8d90) mají od [společného základu](https://github.com/Dawe583/nomo/commit/8bdc7de0d837d2f16a8035ad6aec60b0d19e24a0) 5 a 7 vlastních commitů. Název, aktivita a obsah odpovídají popisu .bota, Git ale totožnost agenta nepotvrzuje. Během kontroly na větvi přibyly dva commity. **Pracovat z aktuálního main, nepřepisovat ani nepřebírat cizí větev.**

## Před integrací: Git konflikt neukáže, Rust ano

Simulace přes `git merge-tree --write-tree` vrátila strom bez textového konfliktu. Na main ale přibylo v `FrameOptions` povinné pole `chat_base_visible: bool`. Tři nové testy na druhé větvi staví celou strukturu bez tohoto pole i bez převzetí z jiné instance. Ve spojeném stromu jde o řádky 239, 677 a 747. Jde o statický nález, ne výsledek kompilace.

| Co ověřit | Důkaz |
|---|---|
| Definice a výpočet viditelnosti chatu | `packages/tui-rs/src/render.rs:3532-3537`, `main.rs:2425` na hlavní větvi |
| Animace při streamování | `packages/tui-rs/src/tests.rs:237` na 888f7ef9 |
| Kurzor v jednořádkovém vstupu a hledání | Stejný soubor, řádek 675 |
| Úvodní obrazovka | Stejný soubor, řádek 745 |

**Postup pro vlastníka integrace:** po obnovení obou větví prověřit, zda problém trvá. Na integrační větvi doplnit u těchto konstruktorů hodnotu podle toho, zda test ukazuje chat (pro odkrytý chat `true`). Nevracet změnu umístění maskota. V cloudu nejdřív `cargo test --manifest-path packages/tui-rs/Cargo.toml --no-run`, pak plné testy Rustu a čerstvý `cargo build` před PTY. Ověřit první prompt, malou šířku, dlouhý rozepsaný text, hledání, překryvné panely, /pet a testy náhledů. Na neměnném stromu navázat kontrolou Workbench a `pnpm test`.

## Rozdělení práce

| Kdo | Doporučený rozsah | Co nezdvojovat |
|---|---|---|
| .bot | [Sedm commitů](https://github.com/Dawe583/nomo/compare/4445ad2d95431d3834a18430e60b789d93deb7fc...888f7ef9698198b136273027775ebead8dee8d90): omezená doba rušení běhu a záznam výsledku, Rust/Wasm předfiltr hledání s přesným vyhodnocením v TS, úzké rozvržení, pohyb, kurzor, výška vstupu, maskování náhledů a PTY. | Neměnit níže uvedených 13 cest. |
| Harness | Samostatná práce na měření v `packages/workbench/src/harness-scores.ts` a jeho testech. Vyhodnotit dostupnost přímého záznamu o opravě či opakování. Bez něj ponechat `first_pass_rate` jako nezměřené, nikoli 0 nebo úspěch. | Neměnit řazení, rušení běhů ani spouštění modelů. Schválení musí odpovídat celému otisku návrhu. |
| TUI | Samostatné testy PTY pro přenos a trvalost textového nastavení modelu recenzenta. Prověřit návod při odmítnutí příkazu: `nomo tui` spustí Rust, pro TS je nutné `nomo tui --frontend ts`. | Neupravovat vykreslování ani společný soubor testů. Změnu hlášek koordinovat s testy, které kontrolují přesný text. Nezavádět správu poskytovatelů v Rustu jako domnělou chybějící funkci. |
| Integrace | Jeden vlastník sdílených souborů a grafu. Před každým předáním znovu porovnat obě větve. | Překryv s main: `main.rs`, `render.rs`, `tests.rs`. Lokální soubor `.nomo/TUI-OWNERSHIP.md` Git ignoruje, jeho nepřítomnost není souhlas s převzetím. |

**Důkazy pro samostatné úkoly:** `harness-scores.ts:517-527` a `harness-scores.test.ts:232-243`; `packages/tui-rs/src/slash.rs:610-627`, `packages/cli/src/tui/rust-frontend.ts:171`. Textové nastavení už prochází přes `packages/workbench/src/tui-transport-server.ts:3505-3567`; starší tvrzení v `docs/HARNESS-SETTINGS.md:144-146` není spolehlivým zadáním nové funkce. Jde o návrhy, nikoli rezervaci cest.

## Co je aktuální a co je historie

1. **Produkt.** `docs/CONTEXT.md`, `DECISIONS.md` a `STANDARDS.md` mají přednost před starými návrhy. Hlavním cílem je správa identit a běhů agentů, Harness je podmínkou verze 1. Plán `docs/superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md:383-533` rozlišuje identitu/OAuth, správu flotily, Harness, omezenou betu a vydání. Lokální ukázka není doklad provozní připravenosti. Nepovažovat staré plány Appwrite, Apple ani prodejní plán VOID za aktivní zadání.
2. **Harness.** Graf z 10. 12. eviduje 274 hotových uzlů, žádný připravený ani aktivní, G11 zrušeno. H17 čeká na nezávislé lidské preference a reprezentativní oddělenou evaluační sadu (`.nomo/work-state.json:6335-6356`). Syntetické výsledky nestačí. Návrhy H1-H3, měření, bandit, vyhledávací index a nástroje D1-D4 z listopadu nekopírovat zpět do fronty. Provozní pravidla: `docs/HARNESS-LEARNING.md`. Úplná shoda s OMP/Prime zůstává podmíněná [doložením smluv poskytovatelů](https://github.com/Dawe583/nomo/issues/131).
3. **TUI.** Rust je od 3. 12. výchozí. Listopadový plán T1-T18 patří k TS, úprava reaktivity po zásahu Pi byla podmíněná a zásah vrácen. Prosincový návrh /pet předběhl [kód na main](https://github.com/Dawe583/nomo/commit/930fa9e5). Matice `docs/TUI-INTERACTION-MATRIX.md` popisuje dnešní ovládání a omezení: snímky buněk PTY nejsou pixelové srovnání s Prime Agentem.
4. **Novější než graf.** `docs/memory/vault/work-log/NOMO Work Log.md:11367-11443` popisuje vyšší editor, validaci pořadí souběžných úkolů, matici ovládání a umístění maskota. Zápis uvádí 25/26 sad při měnícím se stromu. To není zelený výsledek pro kombinaci nynějších větví.
5. **Strategie a vydání.** Obě říjnové roadmapy v `docs/strategy` jsou hypotézy podmíněné ověřením u zákazníků, nikoli schválená implementace. Samostatná rešerše YC není součástí tohoto přehledu. Historické pokyny pro distribuci nenahrazují rozhodnutí o [vydání CLI](https://github.com/Dawe583/nomo/issues/32).

## Přesný rozsah druhé větve

```text
packages/harness-rs/README.md
packages/harness-rs/screen.rs
packages/tui-rs/src/main.rs
packages/tui-rs/src/motion.rs
packages/tui-rs/src/rail.rs
packages/tui-rs/src/render.rs
packages/tui-rs/src/tests.rs
packages/workbench/src/agent-runners/cancellation-order.test.ts
packages/workbench/src/harness-query-screen.test.ts
packages/workbench/src/harness-query-screen.ts
packages/workbench/src/harness-ranking.ts
packages/workbench/src/index.ts
scripts/rust-tui-pty/r_tool_activity_verify.py
```

## Pokrytí a omezení

Index v CSV seskupuje Markdown v `docs/` podle cesty a obsahu na špičkách 75 vzdálených větví: 207 cest na main, dalších 54 jen mimo main, celkem 679 kombinací cesty a obsahu. U každé verze je odkaz na jednu reprezentativní revizi. Na main: 87 kořenových dokumentů, 15 plánů, 49 pod superpowers, 26 strategií, 29 záznamů projektové paměti a 1 kontrakt pod nomo. Soupis je automatický; stav vývoje vychází z cíleného čtení plánů, smluv, grafu, deníku, zdrojů a rozdílů větví, ne z ručního schválení každé historické varianty.

Mimo main jsou mj. návrhy TUI z 28. 10. a 22. 11. na `tui/final` a `tui/opentui-integration-2026-10-31`, starší plán přejmenování na `claude/fleet-main` a listopadový rozbor issues na `fix/issue-127-baseline`. Nejde o aktuální seznam rozpracovaných změn. Kontrola pokrývá zveřejněné větve, nikoli neodeslanou práci na jiném stroji. V cloudu byl dostupný jeden čistý checkout, bez Worktrunku a místního indexu Graphify. Použil jsem Git a verzi poznámek v repozitáři. Žádný zásah do pracovních souborů, kompilace, běh testů, publikace ani sloučení.
