// UI tests for Free up space (src/freeup.ts), over the fake back end.
import { expect, Page, test } from "@playwright/test";

type Call = { cmd: string; args: Record<string, unknown> };
const calls = (page: Page, cmd: string) => page.evaluate((c) => ((window as unknown as { __calls: Call[] }).__calls).filter((x) => x.cmd === c), cmd);
const change = (page: Page, over: Record<string, unknown>) => page.evaluate((o) => Object.assign((window as unknown as { __fake: { freeup: object } }).__fake.freeup, o), over);
const open = async (page: Page) => {
  await page.locator("nav button", { hasText: "Tools" }).click();
  await page.locator("#freeup-open").click();
};
const row = (page: Page, name: string) => page.locator(`[data-freeup="${name}"]`);

test.beforeEach(async ({ page }) => {
  await page.goto("/tests/ui/harness.html");
  await expect(page.locator("nav h1")).toHaveText("Vice Deck", { timeout: 30_000 });
});

test("copies are listed by layer and library, and only the ticked ones go, after a question", async ({ page }) => {
  await open(page);
  await expect(row(page, "VODKA 0.7.0: NVIDIA DLSS")).toContainText("2 files, 110 MB");
  await expect(row(page, "VODKA 0.7.0: Agility SDK")).toContainText("a link to the shared file takes its place");
  // Outside the layers' folders: not ticked by itself.
  const outside = row(page, "VODKA 0.7.0: Streamline");
  await expect(outside).toContainText("other programs or scripts may use it");
  await expect(outside.locator("input")).not.toBeChecked();
  await expect(page.locator('[data-freeup-waiting="larp"]')).toContainText("larp 1.3 still reads its own copies (100 MB)");
  await expect(page.locator("#freeup-total")).toHaveText("Ticked: 3 files, 116 MB");
  await row(page, "VODKA 0.7.0: NVIDIA DLSS").locator("summary").click();
  await expect(page.locator(".modal")).toContainText("D:\\vodka\\dlss\\nvngx_dlssd.dll");

  await row(page, "VODKA 0.7.0: Agility SDK").locator("input").uncheck();
  await page.locator("#freeup-go").click();
  const q = page.locator(".modal-bg.ask");
  await expect(q).toContainText("Move 2 files (110 MB) to the Recycle Bin?");
  await q.getByRole("button", { name: "Cancel" }).click();
  expect(await calls(page, "freeup_move")).toHaveLength(0);
  await page.locator("#freeup-go").click();
  await q.getByRole("button", { name: "Move them" }).click();
  await expect(page.locator(".toast")).toContainText("2 files (110 MB) moved. The space is free once you empty the Recycle Bin.");
  expect((await calls(page, "freeup_move"))[0].args).toEqual({ paths: ["D:\\vodka\\dlss\\nvngx_dlss.dll", "D:\\vodka\\dlss\\nvngx_dlssd.dll"] });
  await expect(page.locator(".modal")).toHaveCount(0);
});

test("a file that couldn't be moved is named", async ({ page }) => {
  await change(page, { stuck: ["D:\\vodka\\D3D12\\D3D12Core.dll"] });
  await open(page);
  await page.locator("#freeup-go").click();
  await page.locator(".modal-bg.ask").getByRole("button", { name: "Move them" }).click();
  await expect(page.locator(".toast.err")).toContainText("2 files (110 MB) moved");
  await expect(page.locator(".toast.err")).toContainText("D3D12Core.dll: in use");
});

test("nothing ticked, nothing to press; nothing found, it says so", async ({ page }) => {
  await open(page);
  for (const b of await page.locator("[data-freeup] input").all()) await b.uncheck();
  await expect(page.locator("#freeup-go")).toBeDisabled();
  await page.locator(".modal button", { hasText: "Close" }).click();
  await change(page, { extras: [], waiting: [] });
  await open(page);
  await expect(page.locator(".modal")).toContainText("No copies to remove.");
  await expect(page.locator("#freeup-go")).toHaveCount(0);
});
