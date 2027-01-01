// No prebuilt desktop installer is published today: every desktop release
// carries zero assets, so a direct asset URL would 404. These are the honest
// destinations for desktop users until a build is actually uploaded.
export const NOMO_RELEASES_URL = "https://github.com/Dawe583/nomo/releases";
export const NOMO_TUI_GUIDE_URL =
  "https://github.com/Dawe583/nomo/blob/main/docs/TUI-WORKSPACE.md";
// The canonical web origin. The old void-tui deployment is dead; this one is
// the live workspace and the address the iOS Home Screen steps name.
export const NOMO_WEB_APP_URL = "https://nomo-vercel-services.vercel.app/";
