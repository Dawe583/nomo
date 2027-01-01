import { ProviderNotice, RunStatus } from "./workspace-status";
import { providerStatus } from "./workspace-state";
import { Icon } from "./icons";
import {
  LazyMotion,
  domAnimation,
  MotionConfig,
  useReducedMotion,
} from "motion/react";
import * as m from "motion/react-m";
import { IntegrationContext } from "./integrations";
import { BrandMark } from "./brand";
import {
  Component,
  type ComponentType,
  type ReactNode,
  lazy,
  Suspense,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { api, ApiError, download, items, json } from "./api";
import { filterPalette } from "./commands.ts";
import {
  Badge,
  Dialog,
  ErrorBox,
  Locale,
  MotionEnabled,
  PageComponent,
  type PageProps,
  useApi,
  useText,
  useAppliedAppearance,
} from "./ui";
// One stylesheet, imported once from the entry module. It used to be a set of
// four loaded in a fixed order with the chat rules inside a lazy chunk, so
// which declaration won depended on when a chunk arrived. The order here is
// the whole cascade: tokens, then the surface, then the chat surface, and
// nothing loads after the entry has painted.
import "./styles.css";
import "./chat.css";
import "./polish.css";
import { ComponentGallery } from "./gallery";
import { isGalleryRequest } from "./gallery-path";
// Imported statically, not through `lazy()`. The sign in screen is the one
// surface a person reaches precisely when they cannot get in, and a lazy chunk
// that has not arrived yet is a blank page in front of the person who needs it
// most. The one shared bundle is also what `inlineDynamicImports` is for.
import {
  ACCOUNT_PROBE_PATH,
  accountCopy,
  gateScreen,
} from "./account-sign-in";
import { AccountSignIn } from "./account-gate";
const PublicDemo = lazy(() =>
  import("./demo").then((module) => ({ default: module.PublicDemo })),
);
const Chat = lazy(() =>
  import("./chat").then((module) => ({ default: module.Chat })),
);
const Documents = lazy(() =>
  import("./documents").then((module) => ({ default: module.Documents })),
);
const Approvals = lazy(() =>
  import("./pages").then((module) => ({ default: module.Approvals })),
);
const Ledger = lazy(() =>
  import("./pages").then((module) => ({ default: module.Ledger })),
);
const Models = lazy(() =>
  import("./pages").then((module) => ({ default: module.Models })),
);
const Overview = lazy(() =>
  import("./pages").then((module) => ({ default: module.Overview })),
);
const Runs = lazy(() =>
  import("./pages").then((module) => ({ default: module.Runs })),
);
const Sessions = lazy(() =>
  import("./pages").then((module) => ({ default: module.Sessions })),
);
const Connections = lazy(() =>
  import("./settings").then((module) => ({ default: module.Connections })),
);
const Settings = lazy(() =>
  import("./settings").then((module) => ({ default: module.Settings })),
);
const ProjectWorkspace = lazy(() =>
  import("./project-workspace").then((module) => ({
    default: module.ProjectWorkspace,
  })),
);
const pageMap: Record<string, ComponentType<PageProps>> = {
  overview: Overview,
  sessions: Sessions,
  runs: Runs,
  documents: Documents,
  approvals: Approvals,
  ledger: Ledger,
  connections: Connections,
  models: Models,
  settings: Settings,
  "project-workspace": ProjectWorkspace,
};
const queryClient = new QueryClient({
  defaultOptions: { queries: { staleTime: 1000, refetchOnWindowFocus: true } },
});
const routes = [
  ["chat", "◇", "Chat", "Chat"],
  ["overview", "◫", "Přehled", "Overview"],
  ["sessions", "≡", "Konverzace", "Conversations"],
  ["runs", "⌁", "Běhy a aktivita", "Runs and activity"],
  ["documents", "▤", "Dokumenty", "Documents"],
  ["approvals", "◈", "Schválení", "Approvals"],
  ["ledger", "▦", "Ledger", "Ledger"],
  ["connections", "⌘", "Nástroje a konektory", "Tools and connections"],
  ["models", "◎", "Modely a spotřeba", "Models and usage"],
  ["project-workspace", "▧", "Projektový pracovní prostor", "Project workspace"],
  ["settings", "⚙", "Nastavení", "Settings"],
];
class AppBoundary extends Component<
  { children: ReactNode },
  { failed: boolean }
> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    if (this.state.failed)
      return (
        <div className="app-recovery" role="alert">
          <BrandMark />
          <h1>NOMO</h1>
          <p>
            {document.documentElement.lang === "cs"
              ? "Rozhraní se nepodařilo načíst. Načtěte aktuální verzi."
              : "The interface could not load. Reload the current version."}
          </p>
          <button className="primary" onClick={() => location.reload()}>
            {document.documentElement.lang === "cs"
              ? "Načíst znovu"
              : "Reload workspace"}
          </button>
        </div>
      );

    return this.props.children;
  }
}
/** The one motion contract, shared by the shell and the internal gallery so
 *  a reduced-motion or motion-off preference reaches both identically. */
function MotionShell({
  motion,
  children,
}: {
  motion: boolean;
  children: ReactNode;
}) {
  const reducedMotion = useReducedMotion();
  return (
    <MotionEnabled value={motion && !reducedMotion}>
      <MotionConfig
        reducedMotion={motion ? "user" : "always"}
        transition={
          motion && !reducedMotion
            ? { duration: 0.24, ease: [0.22, 1, 0.36, 1] }
            : { duration: 0 }
        }
      >
        {children}
      </MotionConfig>
    </MotionEnabled>
  );
}
function Root() {
  const [locale, setLocale] = useState<"cs" | "en">(() =>
    localStorage.getItem("nomo-locale") === "cs" ? "cs" : "en",
  );
  // The internal gallery replaces the whole application before App mounts.
  // That is what keeps it free of workspace data: none of App's provider,
  // session, approval or overview probes ever fire.
  const internal = isGalleryRequest(location);
  useEffect(() => {
    localStorage.setItem("nomo-locale", locale);
    document.documentElement.lang = locale;
    if (internal)
      document.title =
        locale === "en"
          ? "NOMO, Internal component gallery"
          : "NOMO, Interní galerie komponent";
    else
      document.title =
        locale === "en" ? "NOMO, Workspace" : "NOMO, Pracovní prostor";
  }, [locale, internal]);
  return (
    <Locale value={locale}>
      <AppBoundary>
        <Suspense
          fallback={
            <div className="app-loading" role="status">
              NOMO
            </div>
          }
        >
          {internal ? (
            <MotionShell
              motion={localStorage.getItem("nomo-motion") !== "off"}
            >
              <ComponentGallery />
            </MotionShell>
          ) : (
            <App locale={locale} setLocale={setLocale} />
          )}
        </Suspense>
      </AppBoundary>
    </Locale>
  );
}
function App({
  locale,
  setLocale,
}: {
  locale: "cs" | "en";
  setLocale: (s: "cs" | "en") => void;
}) {
  const t = useText();
  // The sentences for the two screens that are not the workspace. Held once
  // here because the gate is reached from three branches and the copy has to
  // be the same sentence in all of them.
  const accountText = accountCopy(t);
  const reducedMotion = useReducedMotion();
  const contextRef = useRef<HTMLElement>(null),
    sidebarRef = useRef<HTMLElement>(null);
  const [sidebarWidth, setSidebarWidth] = useState(
      () => Number(localStorage.getItem("nomo-sidebar-width")) || 224,
    ),
    [contextWidth, setContextWidth] = useState(
      () => Number(localStorage.getItem("nomo-context-width")) || 360,
    );
  const [path, setPath] = useState(location.pathname),
    [drawer, setDrawer] = useState(false),
    [headerOptions, setHeaderOptions] = useState(false),
    [collapsed, setCollapsed] = useState(false),
    [context, setContext] = useState(false),
    [search, setSearch] = useState(false),
    [query, setQuery] = useState(""),
    [appearance, setAppearance] = useState(
      () => localStorage.getItem("nomo-appearance") ?? "system",
    ),
    [online, setOnline] = useState(navigator.onLine),
    [token, setToken] = useState(""),
    [error, setError] = useState<unknown>(),
    [connecting, setConnecting] = useState(false);
  const [motion, setMotion] = useState(
    () => localStorage.getItem("nomo-motion") !== "off",
  );
  useEffect(() => {
    document.documentElement.dataset.motion = motion ? "on" : "off";
    localStorage.setItem("nomo-motion", motion ? "on" : "off");
  }, [motion]);
  const [privateLogin, setPrivateLogin] = useState(false);
  const demo = useApi(
    "/api/demo/status",
    location.protocol === "https:" || path === "/demo",
    60000,
    false,
  );
  const provider = useApi("/api/provider", path !== "/demo");
  // The provider probe doubles as the login check. Every other query below
  // is protected data, so it stays disabled until this probe succeeds.
  const needsAuth =
    provider.error instanceof ApiError &&
    (provider.error.status === 401 || provider.error.status === 403);
  // One probe, asked only while the workspace is refusing this visitor, decides
  // whether the screen in front of them is the account sign in or the
  // workspace access token. It is not polled and not retried: it is a question
  // about which screen to draw, and a second attempt a moment later would only
  // draw the same screen again.
  const accountProbe = useApi(ACCOUNT_PROBE_PATH, needsAuth, 0, false);
  const gate = gateScreen({
    pending: accountProbe.isPending,
    configured: accountProbe.data?.configured === true,
    status:
      accountProbe.error instanceof ApiError
        ? accountProbe.error.status
        : undefined,
  });
  const privateQueries = path !== "/demo" && !needsAuth;
  const prefs = useApi("/api/preferences", privateQueries);
  const initialPreferences = useRef({
    appearance: !localStorage.getItem("nomo-appearance"),
    locale: !localStorage.getItem("nomo-locale"),
  });
  useEffect(() => {
    const value = prefs.data?.preferences;
    if (!value) return;
    if (initialPreferences.current.appearance && value.appearance)
      setAppearance(value.appearance);
    if (
      initialPreferences.current.locale &&
      ["cs", "en"].includes(value.locale)
    )
      setLocale(value.locale);
    initialPreferences.current = { appearance: false, locale: false };
  }, [prefs.data, setLocale]);
  const sessions = useApi(
    "/api/sessions?archived=false&limit=20",
    privateQueries,
  );
  const approvals = useApi("/api/approvals", privateQueries);
  // Topbar queue pill and the running-session banner read the live server
  // overview; unknown stays unknown.
  const overview = useApi("/api/overview", privateQueries);
  // The project workspace is a loopback-only surface. Its nav entry is hidden
  // until the server says this host has it; a direct URL still resolves the
  // route and the page itself explains the unavailable state.
  const capabilities = useApi("/api/capabilities", privateQueries);
  const navRoutes =
    capabilities.data?.projectWorkspace === true
      ? routes
      : routes.filter(([slug]) => slug !== "project-workspace");
  const history = useApi(
    "/api/sessions?q=" + encodeURIComponent(query) + "&limit=50",
    search && privateQueries,
  );
  const [page, sessionId] = path.replace(/^\//, "").split("/");
  const active = routes.find((r) => r[0] === page) ?? routes[0];
  const chatId =
    page === "chat" && sessionId && sessionId !== "new" ? sessionId : undefined;
  const currentDetail = useApi(
    "/api/sessions/" + chatId + "?events=false",
    !!chatId && privateQueries,
  );
  const current =
    currentDetail.data?.session ??
    items(sessions.data, "sessions").find((s) => s.id === chatId);
  const pending = items(approvals.data, "approvals").filter(
    (a) => a.status === "pending",
  ).length;
  function navigate(next: string) {
    const params = new URLSearchParams();
    const workspace = new URLSearchParams(location.search).get("workspace");
    if (workspace) params.set("workspace", workspace);
    const suffix = params.size ? "?" + params : "";
    historyPush(next + suffix);
    setPath(next);
    setDrawer(false);
    setHeaderOptions(false);
    setSearch(false);
    setContext(false);
  }
  function historyPush(next: string) {
    window.history.pushState({}, "", next);
  }
  useEffect(() => {
    const pop = () => setPath(location.pathname);
    window.addEventListener("popstate", pop);
    return () => window.removeEventListener("popstate", pop);
  }, []);
  useEffect(() => {
    const update = () => setOnline(navigator.onLine);
    window.addEventListener("online", update);
    window.addEventListener("offline", update);
    return () => {
      window.removeEventListener("online", update);
      window.removeEventListener("offline", update);
    };
  }, []);
  useAppliedAppearance(appearance);
  useEffect(() => {
    function shortcut(e: KeyboardEvent) {
      if (e.isComposing) return;
      if (e.target instanceof Element && e.target.closest("dialog[open]")) return;
      if ((e.metaKey || e.ctrlKey) && e.key === "k") {
        e.preventDefault();
        setSearch((s) => !s);
      }
      // Cmd+Shift+O opens a fresh chat from anywhere in the app.
      if (
        (e.metaKey || e.ctrlKey) &&
        e.shiftKey &&
        (e.key === "o" || e.key === "O")
      ) {
        e.preventDefault();
        navigate("/chat/new");
      }
      if (e.key === "Escape") {
        if (
          document.activeElement?.closest(".header-actions") &&
          matchMedia("(max-width: 767px)").matches
        )
          document
            .querySelector<HTMLButtonElement>(".mobile-options-toggle")
            ?.focus();
        setDrawer(false);
        setHeaderOptions(false);
        setContext(false);
      }
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, []);
  useEffect(() => {
    const mobile = matchMedia("(max-width:767px)").matches;
    const panel = drawer
      ? sidebarRef.current
      : context && mobile
        ? contextRef.current
        : null;
    if (!panel) return;
    const previous = document.activeElement as HTMLElement | null;
    const focusable = () =>
      Array.from(
        panel.querySelectorAll<HTMLElement>(
          'button,a[href],input,select,textarea,[tabindex="0"]',
        ),
      ).filter((el) => !el.hasAttribute("disabled"));
    focusable()[0]?.focus();
    const trap = (event: KeyboardEvent) => {
      if (event.target instanceof Element && event.target.closest("dialog[open]")) return;
      if (event.key !== "Tab") return;
      const controls = focusable();
      const first = controls[0],
        last = controls.at(-1);
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last?.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first?.focus();
      }
    };
    panel.addEventListener("keydown", trap);
    return () => {
      panel.removeEventListener("keydown", trap);
      previous?.focus();
    };
  }, [drawer, context]);
  useEffect(() => {
    const mobile = matchMedia("(max-width: 767px)");
    const update = () => {
      if (!mobile.matches) setDrawer(false);
    };
    mobile.addEventListener("change", update);
    return () => mobile.removeEventListener("change", update);
  }, []);
  useEffect(() => {
    const viewport = window.visualViewport;
    if (!viewport) return;
    const update = () => {
      const editing =
        document.activeElement instanceof HTMLTextAreaElement ||
        document.activeElement instanceof HTMLInputElement;
      const mobile = matchMedia("(max-width: 767px)").matches;
      document.documentElement.style.setProperty(
        "--mobile-height",
        mobile && editing && viewport.scale === 1
          ? `${viewport.height}px`
          : "100dvh",
      );
    };
    viewport.addEventListener("resize", update);
    document.addEventListener("focusin", update);
    document.addEventListener("focusout", update);
    return () => {
      viewport.removeEventListener("resize", update);
      document.removeEventListener("focusin", update);
      document.removeEventListener("focusout", update);
      document.documentElement.style.removeProperty("--mobile-height");
    };
  }, []);
  const headerActions = (
    <>
      <button
        className="locale-toggle"
        title={t("Přepnout do angličtiny", "Switch to Czech")}
        aria-label={t("Přepnout do angličtiny", "Switch to Czech")}
        onClick={() => {
          const next = locale === "cs" ? "en" : "cs";
          setLocale(next);
          if (!needsAuth)
            void api("/api/preferences", "PATCH", {
              locale: next,
            }).catch(setError);
        }}
      >
        <Icon name="language" />
        <span>{t("English", "Čeština")}</span>
      </button>
      <button
        aria-label={t("Přepnout vzhled", "Toggle theme")}
        onClick={() =>
          setAppearance(
            document.documentElement.dataset.theme === "dark"
              ? "light"
              : "dark",
          )
        }
      >
        <Icon name="theme" />
        <span>{t("Změnit vzhled", "Change appearance")}</span>
      </button>
      <button
        className="motion-toggle"
        aria-label={t("Animace", "Animations")}
        title={t("Zapnout nebo vypnout animace", "Turn animations on or off")}
        aria-pressed={motion}
        onClick={() => setMotion(!motion)}
      >
        <Icon name="motion" />
        <span>{t("Animace", "Animations")}</span>
        <small>{motion ? t("Zapnuto", "On") : t("Vypnuto", "Off")}</small>
      </button>
      {chatId && (
        <button
          onClick={async () => {
            try {
              const result = await api("/api/sessions/" + chatId);
              download(
                "nomo-" + chatId + ".json",
                json(result.session),
                "application/json",
              );
            } catch (e) {
              setError(e);
            }
          }}
          aria-label={t("Export konverzace", "Export conversation")}
        >
          <Icon name="download" />
          <span>{t("Export konverzace", "Export conversation")}</span>
        </button>
      )}
      <button
        onClick={() => {
          setHeaderOptions(false);
          setContext(!context);
        }}
        aria-expanded={context}
        aria-label={t("Otevřít kontext", "Open context")}
      >
        <Icon name="context" /> <span>{t("Kontext", "Context")}</span>
      </button>
    </>
  );
  if (path === "/demo" && !demo.data?.available)
    return (
      <main className="app-loading">
        {demo.error ? (
          <ErrorBox error={demo.error} />
        ) : demo.data ? (
          <div className="app-recovery">
            <h1>NOMO</h1>
            <p>
              {t("Demo nyní není dostupné.", "Demo is currently unavailable.")}
            </p>
            <button onClick={() => navigate("/chat/new")}>
              {t("Otevřít pracovní prostor", "Open workspace")}
            </button>
          </div>
        ) : (
          <p role="status">{t("Načítání dema…", "Loading demo…")}</p>
        )}
      </main>
    );
  if (
    (path === "/demo" || (needsAuth && !privateLogin)) &&
    demo.data?.available
  )
    return (
      <PublicDemo
        motion={motion}
        onMotion={() => setMotion(!motion)}
        onTheme={() =>
          setAppearance(
            document.documentElement.dataset.theme === "dark"
              ? "light"
              : "dark",
          )
        }
        onLocale={() => setLocale(locale === "cs" ? "en" : "cs")}
        onWorkspace={() => {
          setPrivateLogin(true);
          navigate("/chat/new");
        }}
      />
    );
  return (
    <MotionShell motion={motion}>
        <div
          style={
            {
              "--sidebar-width": sidebarWidth + "px",
              "--context-width": contextWidth + "px",
            } as CSSProperties
          }
          className={
            "shell " +
            (page === "chat" || path === "/" ? "chat-shell " : "") +
            (collapsed ? "collapsed " : "") +
            (drawer ? "drawer-open" : "")
          }
        >
          <a href="#main" className="skip-link">
            {t("Přejít na obsah", "Skip to content")}
          </a>
          {drawer && (
            <m.button
              initial={motion && !reducedMotion ? { opacity: 0 } : false}
              animate={{ opacity: 1 }}
              className="scrim"
              aria-label={t("Zavřít menu", "Close menu")}
              onClick={() => setDrawer(false)}
            />
          )}
          <m.aside
            initial={false}
            animate={
              drawer && motion && !reducedMotion
                ? { opacity: [0, 1], x: [-28, 0] }
                : { opacity: 1, x: 0 }
            }
            ref={sidebarRef}
            className="sidebar"
            aria-label={t("Hlavní navigace", "Main navigation")}
          >
            <div className="brand">
              <a
                href="/chat/new"
                onClick={(e) => {
                  e.preventDefault();
                  navigate("/chat/new");
                }}
              >
                <BrandMark className="brand-mark" />
                <strong>NOMO</strong>
              </a>
              <button
                className="collapse-button"
                onClick={() => setCollapsed(!collapsed)}
                aria-label={collapsed
                  ? t("Rozbalit navigaci", "Expand navigation")
                  : t("Sbalit navigaci", "Collapse navigation")}
                aria-expanded={!collapsed}
              >
                <Icon name="collapse" />
              </button>
              <button
                className="drawer-close"
                onClick={() => setDrawer(false)}
                aria-label={t("Zavřít menu", "Close menu")}
              >
                <Icon name="close" />
              </button>
            </div>
            <p className="workspace-name">
              {new URLSearchParams(location.search).get("workspace") ??
                t("Osobní prostor", "Personal workspace")}
            </p>
            <button className="new-chat" onClick={() => navigate("/chat/new")}>
              <Icon name="compose" />
              <span>{t("Nová konverzace", "New conversation")}</span>
            </button>
            <button className="search-button" onClick={() => setSearch(true)}>
              <Icon name="search" />
              <span>{t("Hledat", "Search")}</span>
              <kbd>⌘ K</kbd>
            </button>
            <nav>
              {navRoutes.slice(1, -1).map(([slug, , cs, en]) => (
                <a
                  key={slug}
                  href={"/" + slug}
                  onClick={(e) => {
                    e.preventDefault();
                    navigate("/" + slug);
                  }}
                  className={page === slug ? "active" : ""}
                  aria-current={page === slug ? "page" : undefined}
                  title={t(cs, en)}
                >
                  <span className="nav-icon" aria-hidden="true">
                    <Icon name={slug} />
                  </span>
                  <span>{t(cs, en)}</span>
                  {slug === "approvals" && pending > 0 && (
                    <span className="count">{pending}</span>
                  )}
                </a>
              ))}
            </nav>
            <div className="recent">
              <h2>{t("Nedávné konverzace", "Recent conversations")}</h2>
              {items(sessions.data, "sessions").map((s) => (
                <a
                  className={chatId === s.id ? "active" : ""}
                  key={s.id}
                  href={"/chat/" + s.id}
                  onClick={(e) => {
                    e.preventDefault();
                    navigate("/chat/" + s.id);
                  }}
                  title={s.title ?? s.model}
                >
                  <span aria-hidden="true">
                    {s.status === "running" ? "[>]" : s.pinned ? "⌖" : "·"}
                  </span>
                  <span>{s.title ?? s.model}</span>
                </a>
              ))}
              {!items(sessions.data, "sessions").length && (
                <p className="muted">
                  {t(
                    "Vaše práce začíná novou konverzací.",
                    "Your work starts with a new conversation.",
                  )}
                </p>
              )}
            </div>
            <div className="sidebar-bottom">
              <details className="panel-size">
                <summary>{t("Šířka panelu", "Panel width")}</summary>
                <label>
                  {t("Navigace", "Navigation")}
                  <input
                    type="range"
                    min="216"
                    max="300"
                    step="8"
                    value={sidebarWidth}
                    onChange={(e) => {
                      setSidebarWidth(Number(e.target.value));
                      localStorage.setItem(
                        "nomo-sidebar-width",
                        e.target.value,
                      );
                    }}
                  />
                </label>
              </details>
              <a
                href="/settings"
                onClick={(e) => {
                  e.preventDefault();
                  navigate("/settings");
                }}
              >
                <Icon name="settings" />
                <span>{t("Nastavení", "Settings")}</span>
              </a>
              <div className="connection">
                <span
                  className={
                    online && providerStatus(provider.data) === "ready"
                      ? "connected-dot"
                      : "disconnected-dot"
                  }
                />
                <div>
                  {!online
                    ? t("Offline", "Offline")
                    : provider.isLoading
                      ? t("Připojuji…", "Connecting…")
                      : <ProviderNotice provider={provider.data} />}
                </div>
              </div>
            </div>
          </m.aside>
          <main id="main" tabIndex={-1} inert={drawer}>
            <header
              className="topbar"
              inert={context && matchMedia("(max-width:767px)").matches}
            >
              <button
                className="menu-toggle"
                onClick={() => setDrawer(true)}
                aria-label={t("Otevřít menu", "Open menu")}
              >
                <Icon name="menu" />
              </button>
<div className="page-title">
                <span>
                  {page === "chat" || path === "/"
                    ? (current?.title ??
                        t("Nová konverzace", "New conversation"))
                    : t(active[2], active[3])}
                </span>
                {current && <RunStatus run={current} />}
                {overview.data?.queueCapacity !== undefined && (
                  <Badge className="badge-queue" title={t("Fronta", "Queue")}>
                    {overview.data.queueLength !== null
                      ? `${overview.data.queueLength}/${overview.data.queueCapacity}`
                      : "?/"}
                  </Badge>
                )}
              </div>
              <button
                className="mobile-new-chat"
                aria-label={t("Nová konverzace", "New conversation")}
                onClick={() => navigate("/chat/new")}
              >
                <Icon name="compose" />
              </button>
              <button
                className="mobile-options-toggle"
                aria-label={t("Možnosti zobrazení", "View options")}
                aria-expanded={headerOptions}
                aria-haspopup="dialog"
                onClick={() => setHeaderOptions(!headerOptions)}
              >
                <Icon name="more" />
              </button>
              <div className="header-actions">{headerActions}</div>
              {headerOptions && (
                <Dialog
                  title={t("Možnosti konverzace", "Conversation options")}
                  close={() => setHeaderOptions(false)}
                >
                  <div id="header-actions" className="mobile-action-list">
                    {headerActions}
                  </div>
                </Dialog>
              )}
            </header>
            {!online && (
              <div className="offline" role="status">
                {t(
                  "Jste offline. Koncept zůstává uložený v této kartě.",
                  "You are offline. Your draft is preserved in this tab.",
                )}
              </div>
            )}
            <ErrorBox error={error} />
            {needsAuth ? (
              gate === "account" ? (
                <AccountSignIn
                  probe={accountProbe.data}
                  queryClient={queryClient}
                />
              ) : gate === "loading" ? (
                <div className="connection-gate account-gate">
                  <div className="account-answer" role="status">
                    {accountText.loading}
                  </div>
                </div>
              ) : gate === "unavailable" ? (
                <div className="connection-gate account-gate">
                  <BrandMark className="gate-logo" />
                  <div className="account-answer" role="status">
                    {accountText.unavailable}
                  </div>
                </div>
              ) : (
              <div className="connection-gate">
                <BrandMark className="gate-logo" />
                <h1>
                  {t(
                    "Připojte svůj pracovní prostor.",
                    "Connect your workspace.",
                  )}
                </h1>
                <p>
                  {t(
                    "Zadejte přístupový token pro tento server.",
                    "Enter the access token for this server.",
                  )}
                </p>
                <form
                  onSubmit={async (e) => {
                    e.preventDefault();
                    setConnecting(true);
                    setError(undefined);
                    try {
                      await api("/api/session", "POST", { token });
                      setToken("");
                      await queryClient.invalidateQueries();
                    } catch (e) {
                      setError(e);
                    } finally {
                      setConnecting(false);
                    }
                  }}
                >
                  <label>
                    {t("Přístupový token", "Access token")}
                    <input
                      type="password"
                      required
                      autoComplete="off"
                      value={token}
                      onChange={(e) => setToken(e.target.value)}
                    />
                  </label>
                  <button className="primary" disabled={connecting}>
                    {t("Připojit", "Connect")}
                  </button>
                </form>
              </div>
              )
            ) : (
              <div className="work-area">
                {page === "chat" || path === "/" ? (
                  <div
                    className="chat-container"
                    inert={context && matchMedia("(max-width:767px)").matches}
                  >
                    <Suspense
                      fallback={
                        <p className="route-loading" role="status">
                          {t("Načítání konverzace…", "Loading conversation…")}
                        </p>
                      }
                    >
                      <Chat
                        key={chatId ?? "new"}
                        id={chatId}
                        navigate={navigate}
                        onContext={() => setContext(true)}
                      />
                    </Suspense>
                  </div>
                ) : (
<div
                      key={page}
                      className="page-content"
                      inert={context && matchMedia("(max-width:767px)").matches}
                    >
                      <h1>{t(active[2], active[3])}</h1>
                      <Suspense
                        fallback={
                          <p className="route-loading" role="status">
                            {t("Načítání stránky…", "Loading page…")}
                          </p>
                        }
                      >
                        <PageComponent
                          component={pageMap[page]}
                          navigate={navigate}
                          appearance={appearance}
                          setAppearance={setAppearance}
                          locale={locale}
                          setLocale={setLocale}
                        />
                        {pageMap[page] === undefined && (
                          <p>{t("Stránka nenalezena.", "Page not found.")}</p>
                        )}
                    </Suspense>
                  </div>
                )}
                {context && (
                  <m.aside
                    initial={
                      motion && !reducedMotion ? { opacity: 0, x: 24 } : false
                    }
                    animate={{ opacity: 1, x: 0 }}
                    ref={contextRef}
                    className="context-panel"
                    role={
                      matchMedia("(max-width:767px)").matches
                        ? "dialog"
                        : undefined
                    }
                    aria-modal={
                      matchMedia("(max-width:767px)").matches ? true : undefined
                    }
                    aria-label={t("Kontext", "Context")}
                  >
                    <div className="dialog-heading">
                      <h2>{t("Kontext", "Context")}</h2>
                      <button
                        aria-label={t("Zavřít kontext", "Close context")}
                        onClick={() => setContext(false)}
                      >
                        ×
                      </button>
                    </div>
                    <label className="panel-size">
                      {t("Šířka kontextu", "Context width")}
                      <input
                        type="range"
                        min="320"
                        max="520"
                        step="8"
                        value={contextWidth}
                        onChange={(e) => {
                          setContextWidth(Number(e.target.value));
                          localStorage.setItem(
                            "nomo-context-width",
                            e.target.value,
                          );
                        }}
                      />
                    </label>
                    <IntegrationContext
                      sessionId={chatId}
                      status={current?.status}
                      onManage={() => navigate("/connections")}
                    />
                    {chatId ? (
                      <>
                        <p className="muted">
                          {t(
                            "Dokumenty této konverzace",
                            "Documents in this conversation",
                          )}
                        </p>
                        <Suspense
                          fallback={
                            <p role="status">
                              {t("Načítání dokumentů…", "Loading documents…")}
                            </p>
                          }
                        >
                          <Documents sessionId={chatId} />
                        </Suspense>
                        <button onClick={() => navigate("/ledger")}>
                          {t("Otevřít ledger", "Open ledger")}
                        </button>
                      </>
                    ) : (
                      <p>
                        {t(
                          "Otevřete konverzaci pro zobrazení dokumentů a změn.",
                          "Open a conversation to see its documents and changes.",
                        )}
                      </p>
                    )}
                  </m.aside>
                )}
              </div>
            )}
            <nav
              inert={context}
              className="mobile-nav"
              aria-label={t("Mobilní navigace", "Mobile navigation")}
            >
              {[
                ["/chat/new", "◇", t("Chat", "Chat")],
                ["/overview", "◫", t("Přehled", "Overview")],
                ["/approvals", "◈", t("Schválení", "Approvals")],
              ].map(([href, icon, label]) => (
                <a
                  key={href}
                  aria-current={
                    path === href || (href === "/chat/new" && page === "chat")
                      ? "page"
                      : undefined
                  }
                  href={href}
                  onClick={(e) => {
                    e.preventDefault();
                    navigate(href);
                  }}
                >
                  <span aria-hidden="true">
                    <Icon name={href!.slice(1)} />
                  </span>
                  {label}
                  {href === "/approvals" && pending > 0 ? " " + pending : ""}
                </a>
              ))}
              <button onClick={() => setDrawer(true)}>
                <Icon name="menu" />
                {t("Více", "More")}
              </button>
            </nav>
          </main>
          {search && (
            <Dialog
              title={t("Paleta příkazů", "Command palette")}
              close={() => setSearch(false)}
            >
              <input
                autoFocus
                type="search"
                placeholder={t(
                  "Akce nebo konverzace… (⌘K)",
                  "Actions or conversations… (Cmd+K)",
                )}
                aria-label={t(
                  "Paleta příkazů a hledání konverzací",
                  "Command palette and conversation search",
                )}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
              <ErrorBox error={history.error} />
              <div className="search-results">
                <p className="muted">{t("Akce", "Actions")}</p>
                {filterPalette(
                  [
                    {
                      id: "new",
                      label: t("Nová konverzace", "New conversation"),
                      text: `new ${t("Nová konverzace", "New conversation")} chat`,
                      run: () => navigate("/chat/new"),
                    },
                    ...navRoutes.slice(1, -1).map(([slug, , cs, en]) => ({
                      id: slug,
                      label: t(cs, en),
                      text: `${slug} ${t(cs, en)}`,
                      run: () => navigate("/" + slug),
                    })),
                  ],
                  query,
                ).map((action) => (
                  <button
                    key={action.id}
                    onClick={() => {
                      setQuery("");
                      action.run();
                    }}
                  >
                    <strong>{action.label}</strong>
                  </button>
                ))}
                <p className="muted">{t("Konverzace", "Conversations")}</p>
                {items(history.data, "sessions").map((s) => (
                  <button key={s.id} onClick={() => navigate("/chat/" + s.id)}>
                    <strong>{s.title ?? s.model}</strong>
                    <Badge value={s.status} />
                  </button>
                ))}
              </div>
            </Dialog>
          )}
        </div>
    </MotionShell>
  );
}
createRoot(document.getElementById("root")!).render(
  <QueryClientProvider client={queryClient}>
    <LazyMotion features={domAnimation} strict>
      <Root />
    </LazyMotion>
  </QueryClientProvider>,
);
