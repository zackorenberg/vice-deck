// UI tests: the launcher's front end in Edge, over a fake back end (tests/ui). Development only:
// nothing here is part of `vite build` or the release.
import { defineConfig } from "@playwright/test";

// A second checkout tested at the same time needs a port of its own (UI_PORT=1432), or it would
// use the first one's server and test that code.
const port = process.env.UI_PORT ?? "1431";

export default defineConfig({
  testDir: "tests/ui",
  timeout: 60_000,
  fullyParallel: true,
  reporter: [["list"]],
  use: { baseURL: `http://127.0.0.1:${port}`, channel: "msedge", trace: "off" },
  webServer: { command: `npx vite --port ${port} --strictPort`, url: `http://127.0.0.1:${port}/tests/ui/harness.html`, reuseExistingServer: true, timeout: 60_000 },
});
