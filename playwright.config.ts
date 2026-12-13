// UI tests: the launcher's front end in Edge, over a fake back end (tests/ui). Development only:
// nothing here is part of `vite build` or the release.
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "tests/ui",
  timeout: 20_000,
  fullyParallel: true,
  reporter: [["list"]],
  use: { baseURL: "http://127.0.0.1:1431", channel: "msedge", trace: "off" },
  webServer: { command: "npx vite --port 1431 --strictPort", url: "http://127.0.0.1:1431/tests/ui/harness.html", reuseExistingServer: true, timeout: 60_000 },
});
