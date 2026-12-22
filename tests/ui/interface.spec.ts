// UI tests for the launcher's own dialogs, keyboard use, and what the interface tidy-up added,
// over the fake back end.
import { expect, Page, test } from "@playwright/test";

type Call = { cmd: string; args: Record<string, unknown> };
const calls = (page: Page, cmd: string) => page.evaluate((c) => ((window as unknown as { __calls: Call[] }).__calls).filter((x) => x.cmd === c), cmd);
const nav = (page: Page, label: string) => page.locator("nav button", { hasText: label }).click();

test.beforeEach(async ({ page }) => {
  await page.goto("/tests/ui/harness.html");
  await expect(page.locator("nav h1")).toHaveText("Vice Deck", { timeout: 30_000 });
});

test("a player card works from the keyboard and keeps the focus when the page is drawn again", async ({ page }) => {
  const card = page.locator("#pick-zac");
  await expect(card).toHaveAttribute("aria-pressed", "true");
  await card.focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => calls(page, "select_player")).toHaveLength(1);
  await expect(card).toBeFocused();
});

test("only the dialog on top takes the keyboard, and closing it gives the focus back", async ({ page }) => {
  await page.locator(".card button.more").first().focus();
  await page.keyboard.press("Enter");
  await expect(page.locator(".modal")).toHaveAttribute("role", "dialog");
  // Tab never leaves the dialog for the page behind it.
  for (let i = 0; i < 25; i++) {
    await page.keyboard.press("Tab");
    expect(await page.evaluate(() => !!document.activeElement?.closest("#app"))).toBe(false);
  }
  await page.keyboard.press("Escape");
  await expect(page.locator(".modal")).toHaveCount(0);
  await expect(page.locator(".card button.more").first()).toBeFocused();
});

test("names are asked for in the launcher's own box: Enter takes it, Escape and Cancel don't", async ({ page }) => {
  await nav(page, "Settings");
  const add = page.locator(".split .list").getByRole("button", { name: "+ New profile" });
  const box = page.locator("#ask-text");
  await add.click();
  await expect(box.locator("input")).toBeFocused();
  await box.locator("input").fill("Not this");
  await page.keyboard.press("Escape");
  await expect(box).toHaveCount(0);
  await add.click();
  await box.getByRole("button", { name: "Cancel" }).click();
  expect(await calls(page, "save_profile")).toHaveLength(0);
  await add.click();
  await box.locator("input").fill("Mine");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await calls(page, "save_profile")).length).toBe(1);
});

test("restoring for a locked player asks for the name, and cancelling that restores nothing", async ({ page }) => {
  await page.evaluate(() => { (window as unknown as { __fake: { player: { locked: boolean } } }).__fake.player.locked = true; });
  await page.locator(".card button", { hasText: "Saves" }).first().click();
  await page.locator('.modal-head [data-tab="backups"]').click();
  const restore = page.locator(".modal").getByRole("button", { name: "Restore whole folder" });
  const yes = page.locator(".modal-bg.ask .b.primary");
  await restore.click();
  await yes.click();
  await expect(page.locator("#ask-text")).toContainText("Zac");
  await page.keyboard.press("Escape");
  await expect(page.locator("#ask-text")).toHaveCount(0);
  expect(await calls(page, "restore_backup")).toHaveLength(0);
  await restore.click();
  await yes.click();
  await page.locator("#ask-text input").fill("Zac");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await calls(page, "restore_backup")).length).toBe(1);
  expect(JSON.stringify((await calls(page, "restore_backup"))[0].args)).toContain('"Zac"');
});
