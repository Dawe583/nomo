import { defineConfig } from "nitro";
export default defineConfig({
  modules: ["workflow/nitro"],
  preset: "vercel",
  vercel: { entryFormat: "node" },
  workflow: {
    // The workflow scan defaults to the repository root, which makes the
    // deploy build crawl every checkout under .worktrees/ - each one carries
    // its own copy of cloud/workflow.mjs and none of them has node_modules,
    // so the esbuild pass fails resolving their imports. The only workflow
    // sources in this repository live in cloud/.
    dirs: ["cloud"],
  },
  routes: { "/api/**": { handler: "./cloud/server.mjs", format: "node" } },
  publicAssets: [{ dir: "./dist/web", baseURL: "/" }],
});
