# NOMO na vlastním počítači

> Úplný návod pro provozovatele, včetně všech povrchů, je
> [HANDBOOK.cs.md](HANDBOOK.cs.md). Tento dokument popisuje jen terminálové
> rozhraní a jeho klávesy.

## Psaní a navigace

V Rust klientovi můžeš po spuštění rovnou psát nebo vložit text. Enter odešle zprávu,
Ctrl+J přidá řádek a `/` otevře nabídku příkazů. V klidovém stavu přepne Esc
do navigace. Pak `o` otevře konverzace, `S` nastavení a `?` nápovědu.
Z navigace se k psaní vrátíš Enterem nebo kliknutím do pole. Při aktivním
běhu má Esc přednostně funkci zastavení. Otevřená nabídka zachytí Esc jako první.

## Spuštění

Po instalaci závislostí otevře TUI samotné `nomo`. Z klonu GitHubu postupuj
v kořeni repozitáře:

```sh
pnpm install --frozen-lockfile
pnpm tui:rs # sestaví rust klienta, výchozí frontend `nomo tui`
pnpm setup # jednou, pokud je potřeba zpřístupnit globální příkazy
```

Bez rust binárky `nomo tui` odmítne s návodem k sestavení; `--frontend ts`
zůstává deprecation fallback.

`pnpm setup` je jednorázový krok na počítači, pokud globální adresář pnpm ještě
není v `PATH`; pokud jej spustíš a změní nastavení shellu, otevři nový terminál.
Potom zpřístupni tento checkout jako `nomo` z libovolného adresáře:

```sh
pnpm link --global
nomo
```

Po přesunu klonu nebo výběru jiného klonu příkaz spusť znovu. Bez globální
instalace funguje `pnpm nomo` nebo přímo
`./nomo` na macOS/Linux a `.\nomo.cmd` v PowerShellu či cmd na Windows. Na macOS
lze použít také `NOMO.command` dvojklikem. TUI potřebuje dostupný Node.js 24+ a
pnpm. Interaktivní rozhraní běží přímo v Node.js, bez Bun nebo FFI re-execu.
Není to `tui:preview`: tento příkaz používá skutečný lokální Workbench,
šifrované uložiště, skutečný model a skutečné dokumentové operace.

## Rust frontend (výchozí; operátorský rozsah, nikoli administrace)

Výchozí frontend je Rust (rozhodnutí operátora 2026-12-03 podle záznamu R32 v
`docs/plans/2026-11-26-tui-protocol-boundary.md`). TypeScript frontend zůstává
jako explicitní fallback pro jeden release cycle:

```sh
nomo tui --frontend ts
```

`--once` a `--import-provider` implementuje jen TypeScript frontend; bez
explicitního `--frontend rust` se pro ně vybere TS cesta s vytištěnou poznámkou,
s explicitním `--frontend rust` je kombinace poctivě odmítnuta.

TypeScript frontend je v deprecation horizonu jednoho release cycle: zůstává
plně funkční jako fallback, nové operátorské povrchy se už pro něj neimplementují,
a po cyklu bez sev-one regresí rust klienta se jeho osud rozhodne znovu.

**Historie chatu.** V klientovi v Rustu posouváš historii kolečkem myši.
V režimu navigace listuješ po stránkách klávesami `Page Up` a `Page Down`.
`Home` tě vrátí na začátek historie a `End` na konec. Při psaní tyto dvě klávesy
přesouvají kurzor v rozepsané zprávě. Minimapu vpravo může zobrazit jen
klient v TypeScriptu (`nomo tui --frontend ts`).

**Kontrola po aktualizaci.** V interaktivním terminálu spusť
`nomo tui --view help`. Má se otevřít nápověda, ze které se klávesou `Esc`
vrátíš do chatu. Nepřidávej `--once`: ověřil bys jen TypeScript, ne klienta
v Rustu.

Pokud se místo nápovědy otevře rovnou chat, může CLI spouštět staršího
klienta. Po neúspěšném sestavení může zůstat původní binárka. Je-li klon
aktuální, `nomo update` sestavení neopakuje. Na macOS nebo Linuxu spusť
následující příkazy z kořene klonu, který používáš. V novém klonu nejdřív
nainstaluj závislosti podle oddílu [Spuštění](#spuštění).

```sh
cargo build --locked --release --manifest-path packages/tui-rs/Cargo.toml \
  --target-dir packages/tui-rs/target &&
  NOMO_TUI_RS_BIN="$PWD/packages/tui-rs/target/release/nomo-tui" \
    ./nomo tui --view help
```

Cesta v `NOMO_TUI_RS_BIN` má přednost před sestaveními `debug` i `release`.
Příklad ji nastaví jen pro toto spuštění. Pokud nápověda funguje jen takto,
ověř, že `nomo` používá stejný klon, a starou cestu v nastavení shellu oprav
nebo odstraň.

Wave-4 parita (2026-12-10, vlna r47+): stavový pruh nese animovaný spinner a
fázový popisek běhu (`Waiting for approval` s těžkým caution spinnerem při
čekání na rozhodnutí), kontextový meter se čtvercovými bloky (`ctx ▰▰▱ 45%`),
chip `? 1 queued` dokud čeká prompt ve frontě, attachment chip pro `@path`
zmínky managed dokumentů a umístění `~/cesta větev*` vpravo. Tool řádky
renderují jako lifecycle karty (hlavička `╭─ tool`, tělo s diff/fence/secret
redakcí, patička s dobou trvání) ve třech režimech compact/details/expanded;
Ctrl+O cykluje režim, Ctrl+Shift+O skryje tool řádky úplně. Notices expirují
po 4 s jako TS toasty (bez life baru, dokumentovaná divergence). Kompaktní
režim nese output summary s počty vynechaných řádků přesně jako TS.

NIB pet (vlna r51, 2026-12-10): animovaná maskotka z TS `pet.ts` je portovaná
v `packages/tui-rs/src/pet.rs` - perch forma vpravo v záhlaví na širokém
terminálu, mini forma na úzkém, skrytá podle šířky nebo volby. Stav se odvozuje
z běhu klienta (idle/thinking/streaming/tool/approval/done/error/cancelled) a
caption řádek nese stavové slovo. `/pet` cykluje zapnuto/vypnuto, Alt+N taktéž;
volba se ukládá vedle stavu TUI jako client-local preference a přežije restart.
Integrace je ověřená PTY driverem r51 (10/10) proti debug i release binárce.

Vizuální sjednocení (vlna r52, 2026-12-11): tematický registr ikon
`packages/tui-rs/src/icons.rs` přiřazuje každému slash příkazu, panelu,
nástroji, stavu a typu dokumentu unikátní glyf; unikátnost v rámci tabulek je
písnutá testem, takže žádné dva příkazy nebo panely nemohou sdílet tvar.
Slash paleta, /discover katalog, hlavičky tool karet, kompaktní tool řádky
a stavový pruh je nesou; slash menu přešlo z opakovaných skupinových glyphů
na unikátní per-command ikony, tónové barvy kategorií zůstávají. Assistant
hlas nese role glyph na prvním řádku a pokračování se zarovnává pod text -
jedna skenovací osa pro celý transcript (user ▸, assistant ●, tool karty
vlastní ikony); jde o záměrnou divergenci od holého TS layoutu. Fenced code
bloky se nikdy netisknou jako literální backtickse: blok otevírá cap řádek
s názvem jazyka, obsah nese levý gutter pruh i na zalomených pokračováních
a close cap blok uzavírá; ascii tier degraduje na +/-/|.

Klient je nativní binárka (`packages/tui-rs`) připojená na stejný lokální
Workbench přes verzovaný NDJSON protokol na stdio; serverová strana žije
v `packages/workbench/src/tui-transport-server.ts`. Operátorská parita vln
r18-r46 je doložená historickým plným PTY sweepem: transcript, composer, slash
příkazy, schvalování, modely, usage, ledger, dokumenty s diff náhledy a undo,
nastavení se zápisem, recovery, fronta promptů (Ctrl+Q/Ctrl+Enter zařadí,
Alt+Up/Shift+Up obnoví do composeru), vyhledávání, /filter. Klíče se liší tam,
kde TS vazba koliduje (například `D` dokumenty, `S` nastavení); Rust má navíc
vlastní panely. Tento odstavec popisuje operátorský rozsah, nikoli administraci
a nikoli aktuální vizuální vlnu.

TS fallback zůstává trvale jediným povrchem pro administraci a pro `--once` a
`--import-provider`: patří sem `--once`, `--import-provider`, `/login`,
`/logout`, `/providers`, `/mcp`, `/agents`, `/hooks`, `/init`, `/doctor`,
`/conformance` a file-review family (R27/R32). Rust klient tyto administrační
povrchy neimplementuje; provider administraci odmítá s odkazem na TS-only a
`--once`/`--import-provider` s explicitním `--frontend rust` poctivě odmítne.
Následující `/mcp` a hook/agent správa v tomto dokumentu proto platí pro TS
fallback, pokud není výslovně řečeno jinak. Administrace providerů zůstává mimo
Rust TUI; v CLI povrch tvoří `nomo tui --import-provider` a klíče v prostředí,
samostatný příkaz `nomo provider` neexistuje.

Rust klient má pevnou hustotu `comfortable` a žádné časové značky u řádků.
Obojí je client-local render preference bez wire povrchu (R27); aktuální
operátorský rozsah je záměrně nemění. `/theme` a `/keybindings` jsou také
client-local. Změna hustoty nebo časových značek by vyžadovala nové rozhodnutí
a zůstala by v klientovi.

Přejmenování konverzace umí oba klienti (`/rename`; `/mcp rename` je
samostatné přejmenování MCP konektoru a patří TS fallbacku). Clipboard copy je
hotový: `Alt+Shift+C` v Rust klientovi zkopíruje draft přes OS clipboard s OSC52
záložkou (vazba převzatá z TS `copy-prompt`; dřívější `Ctrl+Y` se vrátilo
readline semantice, viz dál). Výběr myší v Rust klientovi zůstává na nativním
mechanismu terminálu, protože klient zapíná mouse capture, a je dostupný jen
přes override modifikátor terminálu.

Composer v Rust klientovi je readline-grade editor (kontrakt přenesený z TS
`WorkspaceInput`): `Ctrl+K` zabije do konce řádku, `Ctrl+U` do začátku,
`Ctrl+W`/`Ctrl+Backspace`/`Alt+Backspace` zabije slovo zpět, `Alt+D` zabije
slovo vpřed; kill jde do kill-ringu (16 položek, probublávání prázdným slotem),
`Ctrl+Y` vloží poslední yank a `Alt+Y` rotuje ring po yanku; `Ctrl+T`
transponuje znaky, `Ctrl+_` undo a `Ctrl+Shift+Z` redo (legacy terminály
hlásí `Ctrl+_` jako `Ctrl+7`/`Ctrl+-`, klient je chápe stejně), `Alt+B`/`Alt+F`
a `Alt+Left/Right`/`Ctrl+Left/Right` skoky po slovech s hranicemi citlivými
na interpunkci. Kill operace jsou punctuation-aware slovo-ops; yank-pop
vyžaduje kurzor na konci posledního yanku. Prázdné `Ctrl+T`/`Ctrl+_`/`Ctrl+K`
na prázdném bufferu jsou no-op bez hlášky, stejně jako v TS.

Chování při pádu serveru je poctivé ukončení: transport server je stdio
vrstva nad workbenchem v jednom procesu, jeho smrt znamená smrt stavu
konverzace, takže klient obnoví terminál, vypíše poctivý stderr řádek a
skončí rc 0. Přerušené práce se neztrácejí: recovery žurnál je trvanlivý
a další spuštění je nabídne poctivě.

Ověření parity: `bash scripts/rust-tui-pty/final_battery.sh` je historický plný
sweep vln r18-r46 (`r*_verify.py` a `narrow_verify.py` plus transport a cargo
gates). Aktuální vizuální vlna má samostatný
`scripts/rust-tui-pty/r48_visual_verify.py`; výsledek r48 nenahrazuje plný sweep
a plný sweep není důkazem nové vizuální vlny.

Vizuální vlna r48 (fixture/PTY, bez živého providera) ověřila:

- width-tiered hint chips: základní `?`, `Ctrl+P`, `i`, `q` zůstávají už na 40
  sloupcích, širší terminály postupně dostávají `m models`, `A approvals`,
  `/ search`, `o sessions`/`Ctrl+O activity` a scroll klávesy; řádek je
  context-sensitive (běh, pending schválení, composer, hledání);
- `/theme` dosáhne všech osmi palet v Rust klientovi: šesti TS palet
  (`default`, `paper`, `dark`, `high-contrast`, `solarized-light`,
  `solarized-dark`) a dvou palet `omp` a `prime` inspirovaných tématy
  upstream projektů OMP a Prime Agent; symbol presety zůstávají
  `unicode`/`ascii`; `classic` a `nerd` zůstávají TS presety, které Rust
  klient odmítne. Barva je foreground-only a nikdy nenatírá pozadí terminálu;
- non-TTY, `TERM=dumb` nebo `CI` je odmítnuto exit 2 před alternativní
  obrazovkou, raw modem, mouse capture i barvou, stejně jako TS caps gate;
- bare `/` otevře filtrovanou nabídku příkazů; Enter spustí vybraný příkaz, Tab
  doplní, Esc zavře a Down mění výběr. Tool catalog overlay (`/tools`/`T`) je
  pokrytý historickou vlnou r18-r46;
- menu pod 12 řádky nebo pod 24 sloupci se nekreslí a nespotřebovává klávesy; od
  12 řádků zůstává jeden řádek transkriptu, menu sedí nad separátorem a stale
  výběr se clampne; `/edit` a hledání jsou z konzumace menu vyloučeny a výběr se
  resetuje jen při skutečné změně draftu;
- tehdejší minimapa reagovala jen v oblasti přepisu (`BODY_TOP`), od nejstarší
  zprávy nahoře po nejnovější dole. Lišty do oblasti nepatřily, tažení zůstalo
  v jejích mezích a průběžné řádky streamu rozsah neměnily;
- `/compact` se kotví na poslední skutečné wire seq, nikoli na syntetizovaný
  display řádek.

Vlna r153-r155 (2026-12-21): `/theme save` uloží aktuální barevnou paletu jako
výchozí paletu spuštění do verzovaného `tui/state/theme.json` v lokálním TUI
stavu, `/theme forget` ji odstraní a ponechá aktuální sezení beze změny; běžné
přepnutí a `/theme reset` zůstávají jen pro aktuální sezení a platná proměnná
`NOMO_TUI_THEME` má přednost. Poškozený nebo nepodporovaný uložený záznam se
bezpečně ignoruje a selhání zápisu se ohlásí bez vrácení palety. Nastavení
zobrazuje `Retry base delay` s jednotkou `ms` v širokém i kompaktním režimu a
editor, výchozí hodnoty, meze a změnové značky si ponechávají holé celé číslo.
Pod 24 sloupců nebo 8 řádků kreslí nápověda kompaktní indikátor `? help` a
`Esc`, zmrazí skrytý posun klávesnicí i kolečkem a po zvětšení obnoví původní
pozici; Escape vrátí neodeslaný draft. Ověřeno crate testy (735 passed) a
produkčním PTY driverem `r153_154_155_verify.py` (110/110).

Vlna wave3 (2026-12-21): pravý chat rail je z Rust klienta odstraněn úplně.
Transkript používá plnou šířku těla v každé velikosti terminálu, výběr myší
má stejnou hranici a z rail modulu zůstaly jen pomocné funkce pro čištění a
redakci výstupu nástrojů, které volá renderer. Palety `omp` a `prime` se
volí přes `/theme` jako ostatní témata a respektují uloženou výchozí paletu
i proměnnou `NOMO_TUI_THEME`. Nový příkaz `/preset LEVEL` nastaví všech 28
numerických limitů na hodnoty úrovně `low`, `medium`, `high`, `xhigh`,
`max` nebo `absolute` přes existující `settings.patch`; holé `/preset`
ohlásí úroveň, které se řádky na wire právě rovnají, jinak `custom`, a bez
panelu na wire poctivě `unknown`. Hodnoty tabulek v klientovi zrcadlí
`HARNESS_PRESETS` ve workbenchi a server zůstává validační autorita, takže
odchýlená hodnota je odmítnuta jménem, ne tiše upravena. Ověřeno crate testy
(691 passed) a testy workbench, API a webu; PTY baterie v této vlně neběžela,
takže vizuální chování na živém terminálu touto změnou dokázané není.

Limity této evidence: vizuální a compact PTY cesty prošly pod default Node 24
bez transform shimu. Isolated approval PTY smoke (throwaway `/tmp` skript
odstraněný po běhu, skutečný kontrolující terminál přes `pty.fork`, výchozí
`nomo.mjs tui` bez `--frontend`, default Node 24 bez transform shimu, pinned
lokální binárka, inertní lokální `TOOLCALL` fixture s loopback MCP serverem a
lokálním fixture credentialem) prošel bootem, potvrzením konektoru přes skutečnou
consent cestu, pending holdem s nulovým dispatch, deny s nulovým dispatch, druhým
holdem, approve s právě jedním dispatch, žádným druhým dispatch a `q` exit 0 s
obnoveným terminálem. Nešel přes žádný reálný provider, credential, konektor ani
externí provoz.

No tracked `r*` driver však approval nekryje: tento smoke byl throwaway, takže
není tracked-battery ani release evidence. `scripts/rust-tui-pty/base.py`
`scenario_approval` zůstává nefunkční, protože `NOMO_FIXTURE_MODE` je inertní,
chybí approval-mode connector seed, chybí `holds`/`dispatched` state a název
nástroje je neklasifikovaný. Skutečný operátorský tok s živým providerem a lidská
brána boot → send → approve → quit zůstávají neověřené; project workspace
access/apply PTY driver nemá. Nezakládá to nárok na approval ani project-workspace
gate. `/edit` nelze ve fixture otevřít end-to-end (chybí document.read), takže
jeho vyloučení je pinované sdíleným predikátem a r48 keyboard cases, ne editorem
v PTY. V r48 ověřil oblast tehdejší minimapy samostatný test, ne kliknutí
v PTY. Živý provider, produkce a fyzická zařízení zůstávají samostatné brány.

NOMO neposílá výchozí provider ani model (`providerId` a `defaultModel` jsou
`null`): konverzace vybírá z ověřeného katalogu a vyřazené identifikátory
modelů se odmítají. Klíč se čte pouze z proměnné prostředí, nikdy se nezadává
do historie příkazů ani do repozitáře. Bez klíče je stav `Setup required`.
NOMO nikdy tiše nepřepne na jiný provider a nikdy neodhadne cenu. `/sources` ukáže další dostupné zdroje:
OpenCode Zen, TokenRouter, OpenRouter, Anthropic, Google, Groq, DeepSeek,
Vercel AI Gateway, Ollama a LM Studio. Model pro nové konverzace vybírá
ověřený katalog; žádný tichý placený fallback. existující konverzace si
drží vlastní provider/model snapshot.

## První skutečný test

### Katalog a model

Po úspěšném připojení se provider uloží pro nové konverzace; `/models`
umožní vybrat model z ověřeného katalogu. Existující konverzace
zachovají vlastní profil.

### Katalog a editace

- `/tools [text]` hledá mezi skutečnými nástroji aktuální konverzace, nebo
  nástroji pro novou konverzaci. Enter ukáže popis, schéma argumentů a rozsah Undo.
- Delší výsledky nástrojů jsou standardně sbalené. `/expand` přepíná úplný
  výpis a volba přetrvá restart. Původní výsledky i export zůstávají úplné.
- Šipky nahoru/dolů pohybují kurzorem mezi řádky víceřádkového konceptu.
  Ctrl+W maže předchozí slovo, Ctrl+K obsah do konce řádku.
- Vstup sleduje skutečný kurzor i v textu obsahujícím podtržítka.

### Postup

1. Po spuštění lze rovnou psát. `/new` založí novou konverzaci.
2. Napiš: `Vytvoř plán testování a ulož ho do plan.md.` Enter odešle.
3. Chat je jediná základní obrazovka. Napiš `/` pro nabídku příkazů nebo přímo
   `/sessions`, `/documents`, `/ledger`, `/approvals`, `/policy`, `/tools`,
   `/models`, `/usage` či `/help`. Otevře se celoobrazovkový panel. Escape
   nejprve zavře detail nebo filtr; další Escape vrátí do Chatu. Tab v panelu
   vrací do Chatu; při psaní v Chatu zůstává doplňováním.
4. V dokumentech j/k nebo šipky vyberou řádek; Enter otevře obsah.
5. `/edit` otevře lokální editor. Po jeho ukončení TUI zobrazí obsah před/po.
   `y` změnu uloží, Escape zruší. Uložení kontroluje očekávanou revizi.
6. `u` nabídne Undo poslední nevrácené změny vybraného dokumentu. Potvrď až po
   kontrole náhledu. PgUp/PgDn dovolí přečíst celý dlouhý obsah.
7. `/verify` znovu ověří podpisy a řetězce. Enter na ledger záznamu otevře
   úplný záznam včetně hashů, podpisu, capture ID a operátora.
8. `/export ledger`, `/export chat` a `/export document` uloží soubor do
   `nomo-exports/` s právy 0600. Existující soubory nepřepisují.
9. `q` v navigaci nebo Ctrl+C ukončí TUI a obnoví terminál. Již odeslaný
   externí nástroj může ještě dobíhat; automaticky se neopakuje.

TUI má barevné role zpráv, zvýrazněná rozhodnutí a nabídku příkazů. `/`
nabídku otevře, šipky vybírají, Tab doplní a Enter spustí příkaz.
Nabídka přijímá i fuzzy zkratku, například `/rs` pro `/resume`. `/clear`,
`/status`, `/cost`, `/context`, `/permissions`, `/resume` a `/rewind`
používají existující chat, přehled, usage, dokumenty, policy, historii
konverzací a kontrolovaný Undo tok. Nevytvářejí druhou management vrstvu.
`/mcp` je naopak správa MCP konektorů a má vlastní podpříkazy; popis je níže.
Ctrl+R připraví hledání historie. Ctrl+O během běhu přepíná podrobnost
aktivity agenta a nikdy nemění výšku editoru; Ctrl+Shift+O skryje nebo zobrazí
aktivitu nástrojů a uloží volbu pro další relaci. Ctrl+L
překreslí terminál a Ctrl+D ukončí pouze prázdný vstup. Potvrzení editace
a Undo ukazuje unified diff se změněnými úseky místo plného textu před a po.
Při psaní šipka nahoru prochází předchozí pokyny dané konverzace. Po odeslání
zůstává chat připravený k psaní další zprávy; nový požadavek lze odeslat po
skončení běhu. Escape nebo Ctrl+C během běhu zastavuje model. Ctrl+C ve vstupu
nejprve vymaže koncept; s prázdným vstupem ukončí aplikaci.

Běh modelu má animovaný indikátor a pohyb na oddělovači vstupu.
`NOMO_TUI_MOTION=0 pnpm tui` vypne animace.
`NO_COLOR=1 pnpm tui` respektuje monochromatické nastavení terminálu.
`FORCE_COLOR=1` může barvy explicitně zapnout a `NOMO_TUI_COLOR=0` je vždy
vypne. Rozhraní je standardně anglické. Interaktivní výstup používá výchozí
pozadí terminálu a respektuje jeho barevné schopnosti; `--once` zůstává statický
a bez escape sekvencí. Při neinteraktivním výstupu přijímá `COLUMNS` a `LINES`
pro náhled zvoleného rozměru; skutečné rozměry TTY mají přednost.
Malé terminály používají kratší navigaci. Zůstává vlastní ovládání NOMOu pro
ledger a explicitní rozhodnutí; nejde o úplný klon Claude Code.

### Čtení chatu a průběh práce

Chat po úvodní animaci používá kompaktní hlavičku, aby zůstalo více místa
na zprávy. Role vycházejí z událostí Workbenche: uživatel, NOMO, požadavek
nástroje, výsledek a chyba. Nadpisy odpovědi jsou zvýrazněné; fenced code
bloky mají vlastní pozadí, jazyk a čísla řádků. Kód se nevykonává a původní
zprávy se nemění. Jde o terminálové formátování nadpisů a kódových bloků,
ne o úplný Markdown renderer se syntax highlightingem.

Běh ukazuje pulzující indikátor a pohybující se stopu na oddělovači vstupu.
Stav rozlišuje přemýšlení, streamovanou odpověď, požadavek nástroje a čekání
na schválení aktuální konverzace. Čas měří sekundy od posledního uživatelského
pokynu; nejde o odhad zbývající doby. Vypnutí animací nemění aktuálnost dat.

- PgUp/PgDn posouvá o skutečnou výšku obsahu s překryvem dvou řádků.
- Při čtení historie je vidět rozsah řádků. Nové zprávy nepřesunou čtenáře na konec.
- `/bottom` nebo Ctrl+End vrátí chat na živý konec. PgDn na konci obnoví stejné sledování.
- `/find text` vyhledá zprávy aktuální konverzace bez ohledu na velikost písmen.
  Výsledky ukazují celé odpovídající zprávy; PgUp/PgDn je prochází, Escape zavře.
  Vyhledávání zahrnuje uložené zprávy a výsledky nástrojů, nikoli nehotové stream delty.

Ověření tohoto upgradu používá izolovaný fixture provider, testy skutečného
Workbenche a PTY včetně hledání a návratu na živý konec. Kontrola barev vychází
z ANSI snímku skutečného rendereru. Nepotvrzuje dostupnost živého providera.

Alt+Enter vloží nový řádek. Bracketed paste neodesílá zprávy a nepotvrzuje
operace. Escape vrací z detailu nebo ukončí psaní. `/help` obsahuje všechny
příkazy. Rozpracované zprávy jsou uložené šifrovaně mezi spuštěními.

`/retry` vytvoří bezpečnou větev a nabídne potvrzení nového požadavku modelu;
`/branch [seq]` pouze vytvoří větev. Historické nástroje se nepřehrávají,
aktuální dokumenty se kopírují. Po přerušené neúplné tool dávce je větev povinná.

## Schvalování a pravidla

Spravované dokumenty mají pevný kontrakt: čtení R0, zachycené změny R1 s Undo.
Externí nástroj je klasifikován registrem a vyhodnocen pravidly konektoru.
Neznámý nástroj se odmítne. Výchozí policy povoluje R0 a ostatní známé třídy
pozdrží na 300 sekund. Expirace není automatické schválení.

TUI ukazuje třídu, zbývající čas, nástroj, blast radius, číslo pravidla a
odůvodnění. `/approvals` vypisuje odpočet, živý feed absolutní čas expirace.
Argumenty ani workspace v rozhodovacím UI nejsou: ledgerový záznam uchovává
jen `argsDigest`, nikdy payload. `a` připraví schválení, `d` odmítnutí, `y`
potvrdí. Lze uvést důvod:

```text
/approve hold-ID důvod rozhodnutí
/deny hold-ID důvod odmítnutí
```

Rozhodnutí a jeho historie se ukládají šifrovaně. Pending záznam načtený po
přerušení runtime má stav `interrupted` a nelze jej dodatečně uvolnit.
Potvrzení rozhodnutí se nerovná potvrzení dokončeného externího efektu.
Výsledek se kontroluje v ledgeru.

## MCP konektory a souhlas

Tato sekce popisuje TS fallback. Rust klient `/mcp` neimplementuje; MCP správa
patří k TS-only administračnímu povrchu (R27/R32).

`/mcp` vypíše všechny konektory: název, stav souhlasu, počet nástrojů, hosta
bez cesty dotazu a jeden řádek `next` s dalším krokem. Zástupce dokumentů je
zapsaný jako `builtin` a je vždy v použití.

```text
/mcp                                  seznam a další krok pro každý konektor
/mcp inspect ID                       endpoint, policy, facts, mapping, nástroje
/mcp add https://host/mcp [název]     zapíše konektor, nic neodesílá
/mcp probe ID                         jediný odchozí požadavek, až po potvrzení
/mcp confirm ID                       potvrzení prozkoumaného katalogu
/mcp rename ID nový-název             přejmenuje a vrátí konektor do staged
/mcp remove ID                        smaže konektor po kontrole
```

Konektor vzniká ve stavu `staged`: má název, URL a policy, ale žádné nástroje.
Přidání, úprava, načtení i smazání neposílají žádný požadavek. `probe` je jediný
odchozí požadavek a spustí se jen po potvrzení, které jmenuje konkrétního hosta.
Neúspěšný probe nezapíše nic a konektor zůstane `staged` s prázdným katalogem.
`confirm` přijímá jen prozkoumaný katalog, a jen potvrzený konektor dává nástroje
nové konverzaci. Úprava nebo přejmenování vrátí konektor do `staged` a katalog
zahodí. Konverzace, která už běží, si drží snapshot nástrojů a policy, se kterými
začala.

`/mcp inspect` u prozkoumaného konektoru navíc ukáže, co by jeho policy s každým
nástrojem udělala: klasifikaci z registru, mapované jméno, rozhodnutí, pravidlo,
které ho vydalo, a blast radius. Ten zůstává `unknown`, dokud ho neměří
skutečný probe. Nástroj, kterému registr žádnou klasifikaci nedá, se zobrazí jako
zamítnutý, protože tak s ním konverzace také zachází, a nástroj, který si
provider vymyslí, je odmítnut dřív, než se cokoli kontaktuje.

Stav uložený před touto bránou nemá souhlas vůbec uložený. Načte se jako
`staged` s prázdným katalogem, takže existující konektor zůstane neaktivní, dokud
jej operátor znovu neprozkoume a nepotvrdí. To je záměr: nepotvrzený server je
server, jehož nástroje nikdo nečetl.

`/connector-file /absolutní/cesta/connector.json` zapíše konektor stejným způsobem
jako `/mcp add`. Soubor má formát již existujícího Workbench konektoru:

```json
{
  "name": "My local MCP",
  "url": "http://127.0.0.1:9000/mcp",
  "mapping": {},
  "facts": {}
}
```

Endpoint musí reálně existovat. Klasifikační mapping a facts mají odpovídat
ověřeným vlastnostem nástroje; prázdný mapping neznámému nástroji nedá oprávnění.
Případný `token` patří do chráněného lokálního souboru, ne do repozitáře, a
nikdy se nevypisuje do obrazovky ani do detailu.
`/test-connector ID` ověří katalog bez změny stavu.
`/policy-file ID /cesta/policy.yaml` nejprve validuje pravidla a ukáže
potvrzení. Nová pravidla platí pro nové konverzace; stávající si zachovávají
snapshot konektorů a policy.

Externí write nemá automatické dokumentové Undo. TUI takovou záruku neuděluje
samotným připojením MCP. Podrobný stav všech adaptérů je v `RECOVERY-COVERAGE.md`.

## Lokální data a další procesy

- Konverzace, dokumenty, zachycené operace a podpisy: `~/.nomo/workbench`.
- Stav TUI a koncepty: jeho podadresář `tui`, rovněž šifrovaný.
- Vlastní izolovaný prostor: `pnpm tui --data-dir /absolutní/cesta`.
- Cloudová aplikace má vlastní úložiště. TUI do ní automaticky nepřihlašuje.
- Nespouštěj dva zapisující Workbench procesy nad jedním adresářem. Storage
  odmítne přepis změn jiného runtime; nezamění je za vlastní aktuální stav.
- Proxy ledger: `NOMO_LEDGER_DIR`, standardně `~/.nomo/ledger`; TUI čte všechny
  JSONL workspace soubory v této složce. Managed a proxy zdroje rozlišuje.
- Proxy schvalování: `NOMO_APPROVALS_DIR`, jinak
  `~/.nomo/approvals/$NOMO_WORKSPACE` (`default`). Pro konkrétní proxy nastav její
  workspace/adresář. TUI pouze zapisuje požadavky do existující fronty, nevytváří
  konkurenční broker. Výsledek ukazuje jako zařazený, nikoli provedený.
- Bez správného veřejného klíče označí proxy ledger pouze jako ověřenou hash
  integritu. Poškozený ledger se vyznačí a blokuje export; TUI jej neopravuje
  přepsáním důkazů. `NOMO_VERIFY_KEY` umožňuje dodat odpovídající veřejný klíč.

V TS fallbacku karta ledger ukazuje vedle podepsaných záznamů řetězce a naučených pravidel
(`learned:*`) také to, kdo řetězec produkoval. Řádek `harness:current`
ukazuje výchozí harness pro nové konverzace, vybraný agent profile a zda jsou
hooky spustitelné. Každý uložený hook má vlastní řádek `hook:<id>` s
událostí, příkazem a stavem zapnuto/vypnuto; Enter na řádku hook přepne přes
stejnou cestu jako `/hook enable|disable <id>`. Když není uložený žádný hook,
vypíše se explicitní `hook:none`. Každý volitelný agent, vestavěný preset i
uložený profil, má řádek `agent:<id>`; u uloženého profilu panel ukazuje
policy profil, limity, povolené nástroje a zkrácený system prompt. Enter
profil vybere pro nové konverzace (stejná volba jako `/agent <id>`), další
Enter výběr zruší zpět na runtime default. Existující konverzace si vždy
ponechají svůj snapshot. V TS fallbacku lze stejná fakta kdykoli vypsat přes
`/harness`, `/hooks` a `/agents`; Rust klient tyto administrační příkazy
neimplementuje.

Editor je standardně `nano`; `EDITOR` může obsahovat cestu k programu.
Argumenty se bezpečně předávají bez shellu přes JSON pole:

```sh
export NOMO_TUI_EDITOR='["code","--wait"]'
pnpm tui
```

Pokud editor nebo kontrola velikosti selže, jeho chráněný pracovní soubor
zůstane k obnově na cestě uvedené v chybě. Konflikt uložení ponechá náhled změny
v TUI a nic nepřepíše. Escape vědomě zahodí náhled.

## Režimy, fronta a nové příkazy

- Shift+Tab přepíná režim `normal` / `accept` / `plan`; volba přetrvá restart.
  Alt+M otevře provider/model picker pro budoucí konverzace; Alt+P vybere
  model jen pro aktuální konverzaci a pouze v jejím původním provideru.
  Změna je dostupná jen při neaktivní konverzaci, ne během běhu, fronty,
  neznámého výsledku nebo nevyřešené obnovy. Šipky vlevo a vpravo přepínají mezi
  provider listem a katalogem vybraného providera; modely se nikdy neslévají.
  Výběr nastaví model pro nové konverzace. Ctrl+P a Shift+Ctrl+P mimo Chat
  cyklují modely připojeného providera. Chybějící
  katalog nikdy nenahrazujeme odhadovanými modely.
- Režim `plan` předřadí pokynu větu, aby model nejprve navrhl postup a nežádal
  hned nástroje měnící stav. Režim `accept` zkracuje klávesy editace, ale
  schválení externích nástrojů zůstává vždy explicitní. NOMO nikdy nic
  automaticky nepotvrzuje.
- Pokyn odeslaný během běhu se zařadí do fronty a odešle po zastavení běhu.
  Ve stavovém řádku je vidět, zda fronta čeká.
- Ctrl+R nad rozepsaným vstupem hledá v odeslaných pokynech této konverzace,
  opakované stisknutí ukazuje starší shody. Z prázdného vstupu připraví
  `/find` nad textem konverzace.
- Dvojí Escape otevře `/rewind`, tedy seznam obnovitelných kontrolních bodů.
  Obnova jde pouze přes kontrolovaný Undo tok s potvrzením.
- `!příkaz` spustí ohraničený lokální shell s limitem 10 s. Výstup se ukáže
  jednou, nikdy se neukládá do ledgeru a nikdy neobsahuje uložené klíče.
  Příkaz odkazující na pověření nebo klíčový materiál se odmítne.
- `@cesta` doplní Tab z cest spravovaných dokumentů a při odeslání vloží
  citaci obsahu do pokynu. Neznámá cesta odeslání zastaví a vypíše se.
- Potvrzení změny ukazuje unified diff. Klávesa `y` přijme, `n` odmítne,
  Escape zruší. Nic se neaplikuje bez explicitní klávesy.
- Chat footer ukazuje model, nahlášené tokeny a cenu. Nezobrazuje režim,
  čítač kontextu ani počet zpráv. Chybějící hodnoty zůstávají `?`; cena se
  nikdy neodhaduje.
- `/todos` vypíše checklist z reálných zpráv agenta. Přehled ukazuje
  otevřené položky aktuální konverzace.
- `/compact` ukáže lokální výtah z uchovaných zpráv. Souhrn přes providera
  zatím Workbench kontrakt neumí, takže jde o přiznaný fallback.
- `/context` ukáže čísla kontextu aktuální konverzace, `/cost` reálné záznamy
  usage bez odhadů, `/status` stav providera, běhu, fronty a kontextu.
- `/agents` vypíše konverzace a konektory, `/config` cesty a přepínače bez
  tajemství, `/memory` rozsah uchované historie.
- `/login [zdroj]` připojí providera stejným kódem jako `/connect`.
  `/logout` smaže lokální profily a případné staré kopie klíčů ze session
  konfigurací. Historii ponechá čitelnou a pokračování povolí po připojení stejné
  adresy a uloženého protokolu. Starší relace bez uloženého protokolu zůstane
  čitelná, ale nelze ji bezpečně pokračovat; založ novou konverzaci. Odhlášení se
  odmítne během běhu modelu, ověřování providera nebo načítání MCP katalogu.
  Klíč u poskytovatele nezneplatní.
  `/login nvidia` nebo `/connect` bez argumentu znovu povolí připojení přes
  `NVIDIA_API_KEY`.
- `/init` připraví úložiště a v klidové konverzaci založí startovní `plan.md`,
  pokud ještě neexistuje.
- `/hooks`, `/vim`, `/terminal-setup` a `/output-style` nemají obdobu ve
  NOMOu. TUI to řekne rovnou a odkáže na `/expand`.

## Ověření

```sh
pnpm check
node --test packages/cli/src/tui/workspace*.test.ts
python3 scripts/src/verify-tui-terminal.py
pnpm tui --once --view ledger
```

Automatické testy používají izolované úložiště, fixture model a lokální MCP
counter, který neposílá žádný e-mail. Ověřují skutečný capture/runtime/Undo,
konflikty, restart, podpisy, podvržený ledger, identity schválení, blokování
neúplných běhů, UTF-8 a vkládání. PTY test ověřuje skutečný terminál včetně
změny velikosti, potvrzení a čistého ukončení.

Na tomto počítači byl navíc ověřen živý TokenRouter: GLM vytvořil `tui-check.md`
s obsahem `NOMO TUI works.`, TUI obsah načetlo, explicitní Undo odstranilo
dokument a ledger ověřil dvě podepsané operace. Nejde o důkaz bezchybnosti
všech externích providerů, libovolné obnovy napříč systémy ani hotové týmové služby.

## Rust chat controls

Use `/model` and Enter to choose another model from the current conversation's
provider. The change applies to the next turn. With no conversation, the picker
sets the next model. Changing models resets reasoning to its provider default.

Use `/effort` in a settled conversation, or type `/effort high` directly.
Low, medium and high request a level from compatible Chat Completions or
Responses endpoints. The model may reject or ignore a request. Enabled and
disabled use supported native thinking controls. `/effort auto` clears the
override. The composer shows the requested setting.

After a rejected tool name you can type another prompt immediately. NOMO
does not execute the rejected batch. An unknown execution outcome still
requires reconciliation.
