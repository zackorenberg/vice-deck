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

type FakeWin = { __fake: { preview: { vars: object[]; problems: string[] }; state: { config: { installs: { extraEnv: string[] }[] } } } };

test("Show command lists the command and where each variable comes from, and starts nothing", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.evaluate(() => {
    const f = (window as unknown as FakeWin).__fake;
    f.preview.vars = [{ name: "LARP_ONE", value: "1", from: "everyLayer" }];
    f.preview.problems = ["Game executable not found: G:\\gta6.exe"];
  });
  await page.locator("#show-command").click();
  await expect(page.locator("#start-command")).toContainText("vodka.exe");
  await expect(page.locator('[data-var="LARP_GAME_DIR"]')).toContainText("Always sent for this layer type");
  await expect(page.locator('[data-var="LARP_ONE"]')).toContainText("For every layer");
  await expect(page.locator(".modal")).toContainText("Game executable not found");
  await expect(page.locator(".modal")).toContainText("LARP_*, VODKA_*");
  await page.locator("#copy-cmd").click();
  await expect(page.locator(".toast")).toContainText("Copied");
  const text = await page.evaluate(() => navigator.clipboard.readText());
  expect(text).toContain('set "LARP_GAME_DIR=G:\\100%% game"');
  expect(text).toContain('cd /d "D:\\vodka"');
  expect(await calls(page, "play")).toHaveLength(0);
});

test("the player dialog has the name, colour, lock and sync; the rest is on Play", async ({ page }) => {
  await page.locator(".card button.more").first().click();
  const m = page.locator(".modal");
  await expect(m.locator("label.f").first()).toContainText("Name");
  await expect(m.locator("select")).toHaveCount(0);
  await expect(m).toContainText("are on Play");
  await page.keyboard.press("Escape");
  await page.locator("#q-save-manager input").check();
  await expect.poll(async () => (await calls(page, "update_player")).length).toBe(1);
  expect(JSON.stringify((await calls(page, "update_player"))[0].args)).toContain('"copyToSaveManager":true');
});

test("_to_delete is listed with its size, and erased only after a list and a yes", async ({ page }) => {
  await nav(page, "Tools");
  await page.locator("#trash-show").click();
  const bin = page.locator('[data-bin="launcher"]');
  await expect(bin).toContainText("2 items, 5 MB");
  // The copies of larp's own saves are shown and not emptied from here.
  await expect(page.locator('[data-bin="larp"] button.danger')).toHaveCount(0);
  await bin.locator('[data-empty="launcher"]').click();
  const q = page.locator(".modal-bg.ask");
  await expect(q).toContainText("This is permanent");
  await expect(q.locator("#trash-saves")).toContainText("1 of them holds saves");
  await expect(q.locator("li").first()).toContainText("saves-20261202");
  // Enter alone cancels.
  await page.keyboard.press("Enter");
  await expect(q).toHaveCount(0);
  expect(await calls(page, "trash_empty")).toHaveLength(0);
  await bin.locator('[data-empty="launcher"]').click();
  await q.getByRole("button", { name: "Erase for good" }).click();
  await expect(page.locator(".toast")).toContainText("5 MB freed");
  expect((await calls(page, "trash_empty"))[0].args).toEqual({ id: "launcher", names: ["old-mod.dll-20261201", "saves-20261202"] });
  await expect(bin).toHaveCount(0);
});

test.describe("Settings: where each value comes from", () => {
  const key = (page: Page, name: string) => page.locator(".key", { has: page.locator("b", { hasText: name }) });
  const settings = async (page: Page) => { await nav(page, "Play"); await page.locator(".card button", { hasText: "Settings" }).first().click(); };

  test("Changed only leaves out what is the layer's default, and empty sections with it", async ({ page }) => {
    await settings(page);
    await expect(key(page, "Frame-rate cap")).toBeVisible();
    await page.locator("#only-changed").check();
    await expect(key(page, "Frame-rate cap")).toBeHidden();
    await expect(page.locator("#nothing-changed")).toContainText("Nothing is changed here");
    await page.locator("#only-changed").uncheck();
    await key(page, "Frame-rate cap").locator("select").selectOption("60");
    await expect(key(page, "Frame-rate cap")).toContainText("this player's own");
    await page.locator("#only-changed").check();
    await expect(key(page, "Frame-rate cap")).toBeVisible();
    await expect(key(page, "free_text")).toBeHidden();
    await expect(page.locator("h3", { hasText: "[picture]" })).toBeVisible();
    await expect(page.locator("h3", { hasText: "Top of the file" })).toBeHidden();
    // It stays on for the next player or profile, and Search works within it.
    await page.locator("#settings-search").fill("nothing like this");
    await expect(page.locator("#nothing-changed")).toContainText("No setting matches");
  });

  test("a launch variable that wins is named with the place it comes from", async ({ page }) => {
    await page.evaluate(() => { (window as unknown as FakeWin).__fake.preview.vars = [{ name: "LARP_FPS_CAP", value: "30", from: "everyLayer" }]; });
    await settings(page);
    const by = page.locator('[data-set-by="frame_rate"]');
    await expect(by).toContainText("Set by Options & paths: For every layer: LARP_FPS_CAP=30 (it wins)");
    // Only the layer's own lines close the field, as they always did.
    await expect(key(page, "Frame-rate cap").locator("select")).toBeEnabled();
    await page.evaluate(() => { const f = (window as unknown as FakeWin).__fake; f.preview.vars = []; f.state.config.installs[0].extraEnv = ["LARP_FPS_CAP=60"]; });
    await settings(page);
    await expect(by).toContainText("VODKA 0.7.0: extra lines");
    await expect(key(page, "Frame-rate cap").locator("select")).toBeDisabled();
    await page.locator("#only-changed").check();
    await expect(key(page, "Frame-rate cap")).toBeVisible();
  });
});

test.describe("Layer page", () => {
  const open = async (page: Page, tab: string) => {
    await nav(page, "Layers");
    await page.locator("tr", { hasText: "VODKA 0.7.0" }).locator("button", { hasText: "Edit" }).click();
    await page.locator(`[data-layer-tab="${tab}"]`).click();
  };

  test("the Prepare tab says how the layer stands and starts a preparation or a single step", async ({ page }) => {
    await open(page, "preload");
    await expect(page.locator("#layer-page #prepare-status")).toContainText("Not prepared yet");
    await page.locator('[data-step-mode="warm"] button').click();
    expect((await calls(page, "prepare_start"))[0].args).toEqual({ playerId: "zac", installId: "vodka-070", choice: "mode:warm" });
    // Nothing else can start while it runs.
    await nav(page, "Layers");
    await expect(page.locator("#layer-prepare-open")).toBeDisabled();
    await expect(page.locator('[data-step-mode="warm"] button')).toBeDisabled();
  });

  test("the files are one table: the Files tab chooses where each comes from, Check only says it", async ({ page }) => {
    await open(page, "files");
    const row = page.locator('#layer-page table.files [data-component="DLSS"]');
    await expect(row.locator(".from")).toContainText("Beside the exe");
    await expect(row.locator("select")).toHaveCount(2);
    await page.locator("tr", { hasText: "VODKA 0.7.0" }).locator("button", { hasText: "Check" }).click();
    const seen = page.locator('.modal table.files [data-component="DLSS"]');
    await expect(seen.locator(".from")).toContainText("Beside the exe");
    await expect(seen.locator("select")).toHaveCount(0);
  });
});

test.describe("A player's own settings on Play", () => {
  type P = { overrides: Record<string, string> };
  const last = async (page: Page) => ((await calls(page, "update_player")).at(-1)!.args.player as P).overrides;
  const start = async (page: Page, overrides: Record<string, string>, values: Record<string, string> = {}) => {
    await page.evaluate(([o, v]) => {
      const s = (window as unknown as { __fake: { state: { profiles: unknown[]; players: { player: Record<string, unknown> }[] } } }).__fake.state;
      s.profiles.push({ version: 1, id: "four", name: "4x", values: v, options: {}, reshade: "", about: "", iniValues: {} });
      Object.assign(s.players[0].player, { overrides: o, profile: "four" });
    }, [overrides, values]);
    await nav(page, "Settings");
    await nav(page, "Play");
  };
  const fold = "[data-changes='player.zac']";

  test("leftovers of a preset are listed with what the profile has, and can be put back", async ({ page }) => {
    await start(page, { draw_scale: "50%", upscaler: "dlss", frame_rate: "30" }, { upscaler: "dlss", frame_rate: "60" });
    await expect(page.locator("[data-preset='max-fps']")).toHaveAttribute("aria-pressed", "false");
    await page.locator("#q-own-settings").click();
    await expect(page.locator(`${fold} summary`)).toHaveText("Zac's own settings: 3 (2 differ from the profile)");
    const row = (k: string) => page.locator(`${fold} [data-change='${k}']`);
    await expect(row("draw_scale")).toContainText("layer default");
    await expect(row("draw_scale")).toContainText("same as the Max FPS preset");
    await expect(row("frame_rate").locator("td").nth(1)).toHaveText("60");
    await expect(row("frame_rate").locator("td").nth(2)).toHaveText("30");
    await expect(row("frame_rate")).toContainText("set on its own");
    await expect(row("upscaler")).toContainText("the same");
    await row("frame_rate").locator("button").click();
    await expect(row("frame_rate")).toHaveCount(0);
    expect(await last(page)).toEqual({ draw_scale: "50%", upscaler: "dlss" });
    await page.locator("[data-clear-all]").click();
    await page.locator(".modal, .ask").getByRole("button", { name: "Clear", exact: true }).click();
    await expect(page.locator(fold)).toHaveCount(0);
    await expect(page.locator("#q-own-settings")).toHaveCount(0);
    expect(await last(page)).toEqual({});
  });

  test("a preset shows what it changed, and can be undone after one of its settings was changed", async ({ page }) => {
    await start(page, { upscaler_mode: "native" });
    await expect(page.locator("[data-preset='max-fps']")).toHaveAttribute("title", /upscaler_mode: native → performance|: native → performance/);
    await page.locator("[data-preset='max-fps']").click();
    const row = page.locator(`${fold} [data-change='upscaler_mode']`);
    await expect(row).toBeVisible();
    await expect(row.locator("td").nth(1)).toHaveText("native");
    await expect(row.locator("td").nth(2)).toHaveText("performance");
    await expect(row).toContainText("Max FPS preset");
    // As if changed in the game and kept: the preset is no longer lit, but still undone.
    await page.evaluate(() => { (window as unknown as { __fake: { state: { players: { player: P }[] } } }).__fake.state.players[0].player.overrides.draw_scale = "90%"; });
    await nav(page, "Settings");
    await nav(page, "Play");
    await expect(page.locator("[data-preset='max-fps']")).toHaveAttribute("aria-pressed", "false");
    await page.locator("[data-undo-preset]").click();
    await expect(page.locator("[data-undo-preset]")).toHaveCount(0);
    expect(await last(page)).toEqual({ upscaler_mode: "native", draw_scale: "90%" });
  });

  test("a preset chosen over another leaves nothing of the first one behind", async ({ page }) => {
    await page.evaluate(() => {
      const s = (window as unknown as { __fake: { state: { kindDefs: Record<string, { qualityPresets: unknown[] }> } } }).__fake.state;
      s.kindDefs.vodka.qualityPresets.push({ id: "big", label: "Big", about: "More.", settings: { draw_scale: "10%", frame_rate: "30" }, settingsNvidia: {}, settingsOther: {} });
    });
    await start(page, { draw_scale: "77%" });
    await page.locator("[data-preset='big']").click();
    await expect(page.locator("[data-preset='big']")).toHaveAttribute("aria-pressed", "true");
    await page.locator("[data-preset='quality']").click();
    await expect(page.locator("[data-preset='quality']")).toHaveAttribute("aria-pressed", "true");
    expect(await last(page)).toEqual({ upscaler_mode: "quality", draw_scale: "100%", upscaler: "dlss" });
    await page.locator("[data-preset='quality']").click();
    await expect(page.locator("[data-preset='quality']")).toHaveAttribute("aria-pressed", "false");
    expect(await last(page)).toEqual({ draw_scale: "77%" });
  });
});
