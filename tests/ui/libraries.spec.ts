// UI tests for shared libraries (src/libraries.ts), over the fake back end.
import { expect, Page, test } from "@playwright/test";

type Call = { cmd: string; args: Record<string, unknown> };
const calls = (page: Page, cmd: string) => page.evaluate((c) => ((window as unknown as { __calls: Call[] }).__calls).filter((x) => x.cmd === c), cmd);
const nav = (page: Page, label: string) => page.locator("nav button", { hasText: label }).click();
/** Changes the fake libraries before a screen reads them. */
const change = (page: Page, over: Record<string, unknown>) => page.evaluate((o) => {
  const lib = (window as unknown as { __fake: { libraries: { lib: Record<string, object> } } }).__fake.libraries.lib;
  for (const [k, v] of Object.entries(o)) if (v && typeof v === "object" && !Array.isArray(v)) Object.assign(lib[k], v); else lib[k] = v as object;
}, over);
const filesTab = async (page: Page) => {
  await nav(page, "Layers");
  await page.locator("tr", { hasText: "VODKA 0.7.0" }).locator("button", { hasText: "Edit" }).click();
  await page.locator('[data-layer-tab="files"]').click();
};
const yes = (page: Page, label: string) => page.locator(".modal button", { hasText: label }).click();

test.beforeEach(async ({ page }) => {
  await page.goto("/tests/ui/harness.html");
  await expect(page.locator("nav h1")).toHaveText("Vice Deck", { timeout: 30_000 });
});

test("Tools lists each library, and Get runs the script for the libraries folder", async ({ page }) => {
  await nav(page, "Tools");
  const dlss = page.locator('[data-library="dlss 310.9.16"]');
  await expect(dlss).toContainText("Not here yet");
  await expect(page.locator('[data-library="d3d12 1.620.2"]')).toContainText("Ready");
  await dlss.locator('[data-get="dlss"]').click();
  await expect.poll(async () => (await calls(page, "script_plan")).at(-1)?.args).toMatchObject({ file: "Get-Library.cmd", args: ["DLSS", "C:\\L\\libraries"] });
});

test("files found on this PC are copied in", async ({ page }) => {
  await nav(page, "Tools");
  await page.locator("#libs-find").click();
  await expect(page.locator('[data-found-library="nvngx_dlss.dll"]')).toContainText("D:\\other\\dlss");
  await page.locator("#libs-copy-found").click();
  await expect(page.locator('[data-library="dlss 310.9.16"]')).toContainText("Ready");
  await expect(page.locator(".modal")).toHaveCount(0);
  expect((await calls(page, "libraries_add"))[0].args.files).toEqual(["D:\\other\\dlss\\nvngx_dlss.dll"]);
});

test("a damaged library is repaired after a question; unused ones go only when confirmed", async ({ page }) => {
  await change(page, { d3d12: { state: "damaged", damaged: ["D3D12Core.dll"] } });
  await nav(page, "Tools");
  const row = page.locator('[data-library="d3d12 1.620.2"]');
  await expect(row).toContainText("Wrong or damaged file");
  await row.locator('[data-repair="d3d12"]').click();
  await expect(page.locator(".modal")).toContainText("D3D12Core.dll");
  await yes(page, "Repair");
  await expect(row).toContainText("Ready");
  await page.locator("#libs-unused").click();
  await expect(page.locator(".modal")).toContainText("Agility SDK");
  expect(await calls(page, "libraries_remove_unused")).toHaveLength(0);
  await yes(page, "Remove unused");
  await expect(row).toContainText("Not here yet");
});

test("an existing layer keeps its own files until its button is pressed", async ({ page }) => {
  await nav(page, "Tools");
  const layer = page.locator('[data-layer-libs="vodka-070"]');
  await expect(layer).toContainText("Uses its own files");
  expect(await calls(page, "libraries_use")).toHaveLength(0);
  await layer.locator('[data-use-shared="vodka-070"]').click();
  await yes(page, "Use shared libraries");
  await expect(layer).toContainText("Uses the shared libraries");
  expect((await calls(page, "libraries_use"))[0].args).toEqual({ installIds: ["vodka-070"], libraries: [], on: true });
});

test("the Files tab shares one library and goes back", async ({ page }) => {
  await filesTab(page);
  await page.locator('[data-share="dlss"]').click();
  const row = page.locator('[data-component="DLSS"]');
  await expect(row).toContainText("Shared, but: Not here yet");
  await expect(page.locator("#layer-shared")).toContainText("Uses 1 of 2");
  await row.locator('[data-get="dlss"]').click();
  await expect.poll(async () => (await calls(page, "script_plan")).at(-1)?.args).toMatchObject({ file: "Get-Library.cmd", args: ["DLSS", "C:\\L\\libraries"] });
  await page.keyboard.press("Escape");
  await row.locator('[data-unshare="dlss"]').click();
  await expect(row.locator('[data-file-where="DLSS"]')).toBeVisible();
});

test("a different file in the layer's folder is only replaced after a question", async ({ page }) => {
  await change(page, { placed: "blocked" });
  await filesTab(page);
  await page.locator('[data-share="d3d12"]').click();
  const row = page.locator('[data-component="D3D12"]');
  await expect(row).toContainText("was left alone");
  await row.locator('[data-replace="d3d12"]').click();
  expect(await calls(page, "libraries_replace")).toHaveLength(0);
  await yes(page, "Replace");
  await expect(row).toContainText("as a link to the shared file");
});

test("what was typed on the layer page is still there after sharing a library", async ({ page }) => {
  await filesTab(page);
  await page.locator("#layer-folders summary").click();
  await page.locator("#install-dlss5-dir").fill("E:\\DLSS5");
  await page.locator("#install-dlss5-dir").dispatchEvent("change");
  await page.locator('[data-share="dlss"]').click();
  await expect(page.locator("#layer-shared")).toContainText("Uses 1 of 2");
  await page.locator("#layer-page button", { hasText: "Save" }).click();
  expect(((await calls(page, "save_install"))[0].args.install as { dlss5Dir: string }).dlss5Dir).toBe("E:\\DLSS5");
});

test("the libraries folder is on Options & paths, with a note inside OneDrive", async ({ page }) => {
  await change(page, { inOneDrive: true, outside: true, dir: "E:\\OneDrive\\libs" });
  await nav(page, "Options");
  const box = page.locator("#libraries-folder");
  await expect(box.locator("[data-libs-dir]")).toHaveText("E:\\OneDrive\\libs");
  await expect(box.locator("[data-libs-onedrive]")).toBeVisible();
  await expect(box.locator("[data-libs-outside]")).toContainText("stays behind");
  await box.locator("[data-libs-default]").click();
  await page.locator("#libs-dir-copy").click();
  await expect(page.locator("#libraries-folder [data-libs-dir]")).toHaveText("C:\\L\\libraries");
  expect((await calls(page, "libraries_set_dir"))[0].args).toEqual({ path: "", copy: true });
});
