// UI tests for the launcher's tools, options, launch options, mods, Play checks and the run view.
// Run with `pnpm test:ui` (Edge; the fake back end is in fake.ts).
import { expect, Page, test } from "@playwright/test";

type Call = { cmd: string; args: Record<string, unknown> };
const calls = (page: Page, cmd: string) => page.evaluate((c) => ((window as unknown as { __calls: Call[] }).__calls).filter((x) => x.cmd === c), cmd);
const emit = (page: Page, event: string, payload: unknown) =>
  page.evaluate(([e, p]) => (window as unknown as { __emit: (e: string, p: unknown) => Promise<void> }).__emit(e as string, p), [event, payload] as const);
/** Answers the launcher's own "type a name" box. */
const typeName = async (page: Page, name: string) => {
  await page.locator("#ask-text input").fill(name);
  await page.keyboard.press("Enter");
  await expect(page.locator("#ask-text")).toHaveCount(0);
};
const nav = (page: Page, label: string) => page.locator("nav button", { hasText: label }).click();

test.beforeEach(async ({ page }) => {
  await page.goto("/tests/ui/harness.html");
  // The first page load waits for Vite to prepare its dependencies.
  await expect(page.locator("nav h1")).toHaveText("Vice Deck", { timeout: 30_000 });
});

test.describe("Tools: PC checks", () => {
  test("each check runs on its own", async ({ page }) => {
    await nav(page, "Tools");
    const line = page.locator('[data-check-line="gpu"]');
    await expect(line).toContainText("Graphics card");
    await line.locator('[data-run="gpu"]').click();
    await expect(line).toContainText("RTX 5070 Ti");
    const c = await calls(page, "pc_checks");
    expect(c.at(-1)!.args.ids).toEqual(["gpu"]);
    // The others haven't run.
    await expect(page.locator('[data-check-line="pagefile"]')).not.toContainText("Fixed and small");
  });

  test("Run all shows every result, with fix buttons and admin badges", async ({ page }) => {
    await nav(page, "Tools");
    await page.locator("#run-all-checks").click();
    const pf = page.locator('[data-check-line="pagefile"]');
    await expect(pf).toContainText("Fixed and small");
    await expect(pf.locator(".badge", { hasText: "admin" })).toBeVisible();
    await expect(pf.locator("button", { hasText: "Set to System Managed" })).toBeVisible();
    expect((await calls(page, "pc_checks")).at(-1)!.args.ids).toEqual([]);
  });

  test("an admin fix asks first, then applies and checks again", async ({ page }) => {
    await nav(page, "Tools");
    await page.locator("#run-all-checks").click();
    await page.locator('[data-check-line="pagefile"] button', { hasText: "Set to System Managed" }).click();
    const ask = page.locator(".modal-bg.ask");
    await expect(ask).toContainText("administrator rights");
    await expect(ask).toContainText("after a restart");
    await ask.locator("button", { hasText: "Cancel" }).click();
    expect(await calls(page, "pc_fix")).toHaveLength(0);
    await page.locator('[data-check-line="pagefile"] button', { hasText: "Set to System Managed" }).click();
    await page.locator(".modal-bg.ask button", { hasText: "Continue" }).click();
    await expect(page.locator('[data-check-line="pagefile"]')).toContainText("Fixed.");
    expect((await calls(page, "pc_fix"))[0].args.id).toBe("pagefile");
  });
});

test.describe("Tools: install files and shader preparation", () => {
  test("install files list results and copy the script command", async ({ page, context }) => {
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await nav(page, "Tools");
    await page.locator("#check-files").click();
    const dlss = page.locator('[data-component="DLSS"]');
    await expect(dlss).toContainText("Not installed");
    await expect(page.locator('[data-component="D3D12"] button')).toHaveCount(0);
    await dlss.locator("button", { hasText: "Copy command" }).click();
    await expect(page.locator(".toast")).toContainText("Get-DLSS.cmd");
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('"C:\\L\\scripts\\Get-DLSS.cmd" "D:\\vodka"');
    // Run sits above Copy command, and asks first.
    const stack = dlss.locator(".stack button");
    await expect(stack).toHaveText(["Run", "Copy command"]);
    await stack.first().click();
    await expect(page.locator("#script-command")).toHaveText('"C:\\Windows\\system32\\cmd.exe" /c ""C:\\L\\scripts\\Get-DLSS.cmd" "D:\\vodka""');
    await page.locator("#script-cancel").click();
    expect(await calls(page, "run_script")).toHaveLength(0);
  });

  test("Downloads lists the scripts folder; each runs only after showing its command and the internet warning", async ({ page }) => {
    await nav(page, "Tools");
    const d = page.locator("#downloads");
    await expect(d.locator("[data-script]")).toHaveCount(2);
    await expect(d.locator('[data-script="Get-DLSS5.cmd"]')).toContainText("Into VODKA");
    await d.locator('[data-run-script="Get-DLSS5.cmd"]').click();
    const dlg = page.locator("#script-dialog");
    await expect(dlg).toContainText("Run Get-DLSS5.cmd?");
    await expect(dlg.locator("#script-internet")).toContainText("will access the internet");
    await expect(dlg.locator("#script-path")).toHaveText("C:\\L\\scripts\\Get-DLSS5.cmd");
    await expect(dlg.locator("#script-command")).toHaveText('"C:\\Windows\\system32\\cmd.exe" /c ""C:\\L\\scripts\\Get-DLSS5.cmd" "D:\\vodka""');
    await dlg.locator("#script-run").click();
    await expect(page.locator(".toast")).toContainText("running in its own window");
    const run = await calls(page, "run_script");
    expect(run[0].args).toEqual({ file: "Get-DLSS5.cmd", args: ["D:\\vodka"] });
    expect((await calls(page, "script_plan"))[0].args).toEqual(run[0].args);
    await emit(page, "script-ended", { file: "Get-DLSS5.cmd", code: 0 });
    await expect(page.locator(".toast")).toContainText("Get-DLSS5.cmd finished");
  });

  test("Tools has one Prepare button, the same as the one on Play", async ({ page }) => {
    await nav(page, "Tools");
    await page.locator("#tools-prepare").click();
    await page.locator('[data-prepare="quick"]').click();
    expect((await calls(page, "prepare_start"))[0].args).toEqual({ playerId: "zac", installId: "vodka-070", choice: "quick" });
    expect(await calls(page, "tool")).toHaveLength(0);
  });
});

test.describe("Options", () => {
  test("defaults: FPS on, minimize off, admin checks off before Play", async ({ page }) => {
    await nav(page, "Options & paths");
    await expect(page.locator("#opt-fps")).toBeChecked();
    await expect(page.locator("#opt-minimize")).not.toBeChecked();
    await expect(page.locator("#bp-gpu")).toBeChecked();
    await expect(page.locator("#bp-gamefiles")).toBeChecked();
    for (const id of ["pagefile", "nvprofile", "hags"]) await expect(page.locator(`#bp-${id}`)).not.toBeChecked();
  });

  test("saving sends every toggle", async ({ page }) => {
    await nav(page, "Options & paths");
    await page.locator("#opt-minimize").check();
    await page.locator("#opt-fps").uncheck();
    await page.locator("#bp-pagefile").check();
    await page.locator("#bp-gpu").uncheck();
    await page.locator("#launcher-options button", { hasText: "Save" }).click();
    await expect(page.locator(".toast")).toHaveText("Saved.");
    const a = (await calls(page, "save_launcher_options"))[0].args;
    expect(a.showFps).toBe(false);
    expect(a.minimizeWhilePlaying).toBe(true);
    expect(a.checksBeforePlay).toEqual({ pagefile: true, gpu: false });
  });
});

test.describe("Launch options", () => {
  test("an install's options start at the layer default and are saved", async ({ page }) => {
    await nav(page, "Layers");
    await page.locator("tr", { hasText: "VODKA 0.7.0" }).locator("button", { hasText: "Edit" }).click();
    await page.locator('[data-layer-tab="launch"]').click();
    const res = page.locator('select[data-option="resolution"]');
    await expect(res).toHaveValue("2560x1440");
    await expect(page.locator('select[data-option="dlss_preset"]')).toHaveValue("");
    await expect(page.locator('select[data-option="dlss_preset"] option').first()).toHaveText("Layer default");
    await page.locator('select[data-option="dlss_preset"]').selectOption("J");
    await res.selectOption("");
    await page.locator('[data-layer-tab="files"]').click();
    await page.locator("#layer-folders summary").click();
    const d5 = page.locator("#install-dlss5-dir");
    await expect(page.locator("label.f", { has: d5 })).toContainText("DLSS 5 / ReShade folder");
    await expect(d5).toHaveAttribute("placeholder", "dlss5\\ beside the executable");
    await d5.fill("E:\\DLSS5");
    await d5.dispatchEvent("change");
    await page.locator(".panel button", { hasText: "Save" }).click();
    const inst = (await calls(page, "save_install"))[0].args.install as { options: Record<string, string>; dlss5Dir: string };
    expect(inst.options).toEqual({ dlss_preset: "J" });
    expect(inst.dlss5Dir).toBe("E:\\DLSS5");
  });

  test("a player's options start at the install's", async ({ page }) => {
    await page.locator("#q-more > summary").click();
    const res = page.locator('#q-more select[data-option="resolution"]');
    await expect(res).toHaveValue("");
    await expect(res.locator("option").first()).toHaveText("Layer's (2560 × 1440)");
    await expect(page.locator('#q-more select[data-option="dlss_preset"] option').first()).toHaveText("Layer's (layer default)");
    await res.selectOption("1920x1080");
    await expect.poll(async () => (await calls(page, "update_player")).length).toBe(1);
    const p = (await calls(page, "update_player"))[0].args.player as { options: Record<string, string>; mods: string };
    expect(p.options).toEqual({ resolution: "1920x1080" });
    expect(p.mods).toBe("");
  });

  test("adding an install shows its files and offers the admin checks", async ({ page }) => {
    await nav(page, "Layers");
    await page.locator("main button", { hasText: /^Add$/ }).click();
    await page.locator(".panel label", { hasText: "Name" }).locator("input").fill("New VODKA");
    await page.locator(".panel button", { hasText: "Save" }).click();
    const m = page.locator(".modal");
    await expect(m).toContainText("New VODKA added");
    await expect(m.locator('[data-component="DLSS"]')).toBeVisible();
    await expect(m).toContainText("Windows pagefile, NVIDIA shader cache profile, Hardware-accelerated GPU scheduling");
    await m.locator("button", { hasText: "Run these checks" }).click();
    await expect(m.locator('[data-check="pagefile"]')).toContainText("Fixed and small");
    expect((await calls(page, "pc_checks")).at(-1)!.args.ids).toEqual(["pagefile", "nvprofile", "hags"]);
  });
});

test.describe("Mods", () => {
  test("lists both folders and turns a mod on", async ({ page }) => {
    await nav(page, "Tools");
    await page.locator("main button", { hasText: "Mods…" }).click();
    const inst = page.locator('.modal [data-scope="install"]').first();
    await expect(inst).toContainText("ViceHook.dll");
    await expect(page.locator('.modal [data-scope="player"]').first()).toContainText("Empty.");
    await inst.locator('[data-mod="fov.asi"] input[type=checkbox]').check();
    const c = (await calls(page, "mods_set_enabled"))[0].args;
    expect(c).toMatchObject({ scope: "install", name: "fov.asi", on: true });
    await expect(page.locator('.modal [data-mod="fov.asi"] input[type=checkbox]')).toBeChecked();
  });

  test("removing asks first", async ({ page }) => {
    await nav(page, "Tools");
    await page.locator("main button", { hasText: "Mods…" }).click();
    await page.locator('.modal [data-mod="ViceHook.dll"] button', { hasText: "Remove" }).click();
    await expect(page.locator(".modal-bg.ask")).toContainText("_to_delete");
    await page.locator(".modal-bg.ask button", { hasText: "OK" }).click();
    expect((await calls(page, "mods_remove"))[0].args.name).toBe("ViceHook.dll");
  });
});

test.describe("Play", () => {
  test("a failed check before Play asks, and Cancel doesn't start", async ({ page }) => {
    await page.evaluate(() => (window as unknown as { __fake: { setBeforePlay: (c: unknown[]) => void } }).__fake.setBeforePlay([
      { id: "gamefiles", title: "Game files", status: "bad", detail: "Missing: appdata0.rpf.", fix: null, admin: false, reboot: false },
    ]));
    await page.locator("button", { hasText: "Play as Zac" }).click();
    const m = page.locator(".modal");
    await expect(m).toContainText("Before you play");
    await expect(m).toContainText("Missing: appdata0.rpf.");
    await m.locator("button", { hasText: "Cancel" }).click();
    expect(await calls(page, "play")).toHaveLength(0);
    await page.locator("button", { hasText: "Play as Zac" }).click();
    await page.locator(".modal button", { hasText: "Play anyway" }).click();
    expect(await calls(page, "play")).toHaveLength(1);
    expect((await calls(page, "pc_checks")).every((c) => c.args.beforePlay === true)).toBe(true);
  });

  test("with nothing failing, Play starts straight away", async ({ page }) => {
    await page.locator("button", { hasText: "Play as Zac" }).click();
    await expect(page.locator("main h2")).toContainText("Play");
    expect(await calls(page, "play")).toHaveLength(1);
  });

  test("the run view shows FPS and frame time", async ({ page }) => {
    await page.locator("button", { hasText: "Play as Zac" }).click();
    await expect(page.locator("#runpanel")).toBeVisible();
    await emit(page, "run-progress", { left: 0, done: null, total: null, queued: null, complete: true, elapsedSecs: 60, rate: null, etaSecs: null, fps: 59.6, frameMs: 16.78 });
    await expect(page.locator("#fps")).toHaveText("60 FPS · 16.8 ms");
    await expect(page.locator("#runpanel")).toContainText("pipelines loaded");
  });

  test("the run view says whether shaders or pipelines are left", async ({ page }) => {
    await page.locator("button", { hasText: "Play as Zac" }).click();
    const at = { left: null, done: 22528, total: 25985, queued: null, complete: false, elapsedSecs: 60, rate: null, etaSecs: null, fps: null, frameMs: null };
    await emit(page, "run-progress", { ...at, unit: "shaders" });
    await expect(page.locator("#runpanel")).toContainText("3457 shaders left");
    await emit(page, "run-progress", { ...at, unit: "" });
    await expect(page.locator("#runpanel")).toContainText("3457 pipelines left");
  });

  test("FPS stays hidden when turned off", async ({ page }) => {
    await page.evaluate(() => { (window as unknown as { __fake: { state: { config: { showFps: boolean } } } }).__fake.state.config.showFps = false; });
    await nav(page, "Play");
    await page.locator("button", { hasText: "Play as Zac" }).click();
    await emit(page, "run-progress", { left: 0, done: null, total: null, queued: null, complete: true, elapsedSecs: 60, rate: null, etaSecs: null, fps: 60, frameMs: 16.7 });
    await expect(page.locator("#runpanel")).toContainText("pipelines loaded");
    await expect(page.locator("#fps")).toHaveCount(0);
  });

  test("minimized play: idle, then reading the log, then the crash explained", async ({ page }) => {
    await page.locator("button", { hasText: "Play as Zac" }).click();
    await emit(page, "run-idle", true);
    await expect(page.locator("#runpanel")).toContainText("idle until the game exits");
    // Progress is never sent while idle; the panel ignores nothing else either.
    await emit(page, "run-idle", false);
    await expect(page.locator("#runpanel")).toContainText("Reading the session log");
    await page.evaluate(() => { (window as unknown as { __fake: { state: { running: unknown } } }).__fake.state.running = null; });
    await emit(page, "run-ended", {
      mode: "play", playerId: "zac", code: -2147483645, elapsedSecs: 600, summary: "0 h 10 min, backup made, 0 new saves archived", backup: null, archived: 0,
      settingsChanges: [], log: "C:\\L\\run.log", notes: [], shaderSummary: null,
      crash: "larp: unhandled exception 0x80000003 at larp-image-b99f.dll+0x3e42541",
      errors: [{ id: "missing-ttdb", codes: ["0x80000003"], logPatterns: [], title: "Missing game file: ttdb_graphics.ttpf", causes: ["The file is missing."], steps: ["Re-copy the game dump."], actions: [], source: "test" }],
    });
    await expect(page.locator("main")).toContainText("Missing game file: ttdb_graphics.ttpf");
    await expect(page.locator("#crash")).toContainText("0x3e42541");
    await expect(page.locator("main")).toContainText("Exit code -2147483645 (0x80000003)");
  });

  test("the end of a game run shows its average, median and 1% low FPS and what held it back", async ({ page }) => {
    await page.locator("button", { hasText: "Play as Zac" }).click();
    await page.evaluate(() => { (window as unknown as { __fake: { state: { running: unknown } } }).__fake.state.running = null; });
    await emit(page, "run-ended", {
      mode: "play", playerId: "zac", code: 0, elapsedSecs: 700, summary: "0 h 11 min, backup made, 0 new saves archived", backup: null, archived: 0,
      settingsChanges: [], log: "C:\\L\\run.log", notes: [], shaderSummary: null, crash: null, errors: [],
      perf: { avgFps: 28.49, medianFps: 29.3, low1Fps: 12.3, frames: 19083, secs: 669.8, bound: "cpu", gpuBusy: 71.2, gpuShare: 12, cpuShare: 80, cappedShare: 8 },
    });
    const perf = page.locator("#perf");
    await expect(perf.locator(".stat-v")).toHaveText(["28", "29", "12"]);
    await expect(perf.locator("#perf-bound")).toContainText("Mostly CPU-bound");
    await expect(perf.locator("#perf-bound")).toContainText("GPU 71% busy on average");
    await expect(perf.locator("#perf-bound")).toContainText("CPU-bound 80%");
  });

  test("the live log can be turned off and on while playing", async ({ page }) => {
    await page.locator("button", { hasText: "Play as Zac" }).click();
    await expect(page.locator("#log")).toBeVisible();
    await page.locator("#live-log").uncheck();
    expect((await calls(page, "set_live_log")).at(-1)!.args).toEqual({ on: false });
    await expect(page.locator("#log")).toHaveCount(0);
    await expect(page.locator("#live-off")).toBeVisible();
    await page.locator("#live-log").check();
    await expect(page.locator("#log")).toBeVisible();
    // A minimized game: the switch brings its log file's lines in.
    await emit(page, "run-idle", true);
    await expect(page.locator("#runpanel")).toContainText("idle until the game exits");
    await page.locator("#live-log").check();
    expect((await calls(page, "set_live_log")).at(-1)!.args).toEqual({ on: true });
    await emit(page, "run-lines", ["line one", "line two"]);
    await expect(page.locator("#log")).toContainText("line two");
    // The back end says it was turned off (the window minimized again).
    await emit(page, "run-live", false);
    await expect(page.locator("#log")).toHaveCount(0);
  });

  test("a shader preparation run ends with its counts and warnings", async ({ page }) => {
    await emit(page, "run-ended", {
      mode: "translate", playerId: "zac", code: 0, elapsedSecs: 120, summary: "Translate ended (code 0) after 2 min", backup: null, archived: 0, settingsChanges: [], errors: [], log: "x", crash: null,
      shaderSummary: "Shader preparation finished: 40 / 40 · 30 cached · 8 newly translated · 1200 pipelines · 2 skipped",
      notes: ["3 replacement shaders in the shader-replace folder are retired by this version."],
    });
    await page.locator("nav button.run").click();
    await expect(page.locator("#shader-summary")).toContainText("8 newly translated");
    await expect(page.locator("main")).toContainText("retired by this version");
  });
});

test.describe("Find installs next to the launcher", () => {
  test("shows every install with progress; one level by default, further up when ticked", async ({ page }) => {
    await nav(page, "Layers");
    await page.locator("#find-installs").click();
    const m = page.locator(".modal");
    await expect(m.locator("#find-wider")).not.toBeChecked();
    await expect(m.locator("#find-status")).toContainText("2 layers found, 1 not added yet");
    await expect(m.locator("#find-bar > div")).toHaveAttribute("style", /width: 100%/);
    await expect(m.locator('[data-found="VODKA 0.7.0"]')).toContainText("already added");
    await expect(m.locator('[data-found="VODKA 0.7.0"] button')).toHaveCount(0);
    expect((await calls(page, "find_installs"))[0].args.wider).toBe(false);
    await m.locator("#find-wider").check();
    await expect(page.locator(".modal #find-status")).toContainText("3 layers found");
    await expect(page.locator(".modal")).toContainText("VODKA old");
    expect((await calls(page, "find_installs")).at(-1)!.args.wider).toBe(true);
    // Use fills the form.
    await page.locator('.modal [data-found="larp 1.3"] button', { hasText: "Use" }).click();
    await expect(page.locator(".panel h3", { hasText: "New layer" })).toBeVisible();
    await expect(page.locator(".panel label", { hasText: "Name" }).locator("input")).toHaveValue("larp 1.3");
  });

  test("the progress bar moves while searching", async ({ page }) => {
    await nav(page, "Layers");
    await page.locator("#find-installs").click();
    await expect(page.locator(".modal #find-status")).toContainText(/of 2: C:\\dir/);
    await expect(page.locator(".modal #find-status")).toContainText("found");
  });
});

test("a release zip is unpacked into a folder of its own and fills in the new layer form", async ({ page }) => {
  await nav(page, "Layers");
  await page.locator("#import-zip").click();
  await expect(page.locator("#zip-holds")).toContainText("bin\\larp.exe: 12 files, 5 MB");
  await page.locator("#zip-name").fill("taken");
  await page.locator("#zip-import").click();
  await expect(page.locator("body")).toContainText("is there already");
  await page.locator("#zip-name").fill("larp-new");
  await page.locator("#zip-import").click();
  await expect(page.locator("#layer-page h3")).toHaveText("New layer");
  await expect(page.locator("#layer-page label", { hasText: "Name" }).locator("input")).toHaveValue("larp-new");
  await expect(page.locator(".modal")).toHaveCount(0);
  expect((await calls(page, "layer_zip_unpack")).at(-1)!.args).toMatchObject({ folder: "D:\\deck\\imported-layers", name: "larp-new" });
  expect((await calls(page, "find_installs")).at(-1)!.args.folder).toBe("D:\\deck\\imported-layers\\larp-new");
});

test.describe("Layer types", () => {
  const files = [
    { file: "bad.json", id: "", label: "", changesBuiltIn: false, state: "broken", notes: ["\"format\" should be 1"], commands: [] },
    { file: "suspect.json", id: "victory-suspect", label: "Victory Suspect", changesBuiltIn: false, state: "new", notes: ["nothing reads the field lable"],
      commands: [{ what: "Play", line: "victory-suspect.exe run {gameExe}", admin: false }, { what: "NVIDIA shader cache profile", line: "victory-suspect.exe nvprofile", admin: true }] },
  ];

  test("a new file shows what it adds and can run until it is seen; a broken one says why", async ({ page }) => {
    await page.evaluate((f) => { (window as unknown as { __fake: { state: { typeFiles: unknown } } }).__fake.state.typeFiles = f; }, files);
    await nav(page, "Layers");
    await page.locator("#type-files-reload").click();
    expect(await calls(page, "reload_layer_types")).toHaveLength(1);
    const added = page.locator('[data-type-file="suspect.json"]');
    await expect(added).toContainText("adds Victory Suspect");
    await expect(added).toContainText("nothing reads the field lable");
    await expect(added.locator('[data-command="Play"] .badge')).toHaveCount(0);
    await expect(added.locator('[data-command="NVIDIA shader cache profile"] .badge')).toHaveText("as administrator");
    await expect(page.locator('[data-type-file="bad.json"]')).toContainText('"format" should be 1');
    await page.locator("#type-files-seen").click();
    await expect(added.locator("[data-command]")).toHaveCount(0);
    await expect(page.locator("#type-files-seen")).toHaveCount(0);
    await expect(page.locator('[data-type-file="bad.json"]')).toBeVisible();
  });
});

test("a new layer's .cmd variables are offered, and only ticked ones are saved", async ({ page }) => {
  await nav(page, "Layers");
  await page.getByRole("button", { name: "Find layers next to the launcher" }).click();
  await page.locator(".modal .row", { hasText: "larp 1.3" }).getByRole("button").last().click();
  const list = page.locator("#cmd-vars");
  const tick = (file: string, name: string) => list.locator(`[data-cmd-file="${file}"] [data-cmd-var="${name}"] input`);
  await expect(tick("larp-env.cmd", "LARP_RT")).toBeChecked();
  await expect(tick("play.cmd", "LARP_ANISO_16")).not.toBeChecked();
  await expect(list.locator("[data-cmd-unread]")).toContainText("set /p LARP_RESOLUTION");
  // Another file's value for the same name replaces the first.
  await tick("play.cmd", "LARP_RT").check();
  await expect(tick("larp-env.cmd", "LARP_RT")).not.toBeChecked();
  await list.getByRole("button", { name: "Tick all" }).click();
  await tick("play.cmd", "LARP_RT").uncheck();
  await page.locator("#layer-page").getByRole("button", { name: "Save", exact: true }).click();
  const saved = (await calls(page, "save_install")).at(-1)!.args.install as { extraEnv: string[] };
  expect(saved.extraEnv).toEqual(["LARP_ANISO_16=1"]);
});

test("the version shows, and a cache inside .larp-root is a warning, not a problem", async ({ page }) => {
  await expect(page.locator("#version")).toHaveText("v1.0.0-rc.1");
  await nav(page, "Layers");
  const row = page.locator("tr", { hasText: "VODKA 0.7.0" });
  // No settings.ini of the layer's own yet: its status says so (a note, not a problem).
  await expect(row.locator(".warn").first()).toHaveText("Needs its first Prepare (it makes the settings list)");
  await expect(row.locator(".warn").nth(1)).toContainText("Fine for a release or portable layer");
});

test.describe("DLSS 5", () => {
  test("files go in their own folder, then the player turns it on", async ({ page }) => {
    await nav(page, "Tools");
    await page.locator("#open-dlss5").click();
    const m = page.locator(".modal").first();
    await expect(m.locator("#dlss5-files")).toContainText("Not set up");
    await expect(m.locator("#dlss5-cmd")).toHaveText('scripts\\Get-DLSS5.cmd "D:\\vodka"');
    await expect(m.locator(".cmd-row .stack button")).toHaveText(["Run", "Copy command"]);
    await m.locator("#dlss5-add").click();
    expect((await calls(page, "dlss5_add_files"))[0].args.files).toEqual(["D:\\dl\\nvngx_dlssnr.dll", "D:\\dl\\ReShade64.dll", "D:\\dl\\renodx-dlss5.addon64"]);
    await expect(page.locator(".modal #dlss5-files")).toContainText("Incomplete");
    await page.locator(".modal button", { hasText: "Copy DLSS from the normal folder" }).click();
    await expect(page.locator(".modal #dlss5-files")).toContainText("Ready");
    await expect(page.locator(".modal #dlss5-model")).toContainText("RTX 50");
    await page.locator(".modal #dlss5-player").selectOption("install");
    await expect.poll(async () => ((await calls(page, "update_player"))[0]?.args.player as { options: Record<string, string> } | undefined)?.options.reshade).toBe("install");
    await expect(page.locator(".modal")).toContainText("Now on for");
    await page.locator(".modal button", { hasText: "Remove…" }).click();
    await page.locator(".modal-bg.ask button", { hasText: "OK" }).click();
    await expect(page.locator(".modal #dlss5-files")).toContainText("Not set up");
  });

  test("DLSS 5 isn't an install or player launch option any more: it is chosen with its ReShade setup", async ({ page }) => {
    await page.locator(".card button.more").first().click();
    await expect(page.locator(".modal")).not.toContainText("DLSS 5 (experimental)");
  });
});

test("a player's Saves: Live slots, All saves, Backups, with the open one coloured", async ({ page }) => {
  await page.locator(".card button", { hasText: "Saves" }).first().click();
  const head = page.locator(".modal .modal-head");
  await expect(head.locator("h2")).toHaveText("Zac: saves");
  await expect(head.locator("button[data-tab]")).toHaveText(["Live slots", "All saves", "Backups", "Sessions"]);
  await expect(head.locator('[data-tab="saves"]')).toHaveClass(/primary/);
  await expect(head.locator('[data-tab="slots"]')).not.toHaveClass(/primary/);
  await head.locator('[data-tab="slots"]').click();
  await expect(head.locator('[data-tab="slots"]')).toHaveClass(/primary/);
  await expect(head.locator('[data-tab="saves"]')).not.toHaveClass(/primary/);
  await expect(page.locator(".modal")).toContainText("slot0");
});

test("the Play panel has the mods and DLSS 5 switches, saved for the player as they change", async ({ page }) => {
  const play = page.locator(".panel.play");
  await expect(play.locator("#q-mods")).toBeVisible();
  // Off by default, whatever the install says.
  await expect(play.locator("#q-reshade option").first()).toHaveText("Profile's (Off)");
  await expect(play).toContainText("not set up");
  await play.locator("#q-reshade").selectOption("install");
  await expect.poll(async () => ((await calls(page, "update_player")).at(-1)?.args.player as { options: Record<string, string> })?.options).toEqual({ reshade: "install" });
  await expect(play).toContainText("Play will refuse until it is");
  await play.locator("#q-mods").selectOption("off");
  await expect.poll(async () => ((await calls(page, "update_player")).at(-1)?.args.player as { mods: string })?.mods).toBe("off");
  // The rest of the launch options sit folded underneath, without DLSS 5 twice.
  await play.locator("#q-more summary").click();
  await expect(play.locator("#q-more select")).not.toHaveCount(0);
  await expect(play.locator("#q-more #q-opt-dlss5")).toHaveCount(0);
});

test("the larp-folder switch is in the Play panel and saved for the player", async ({ page }) => {
  const box = page.locator("#q-larp input");
  await expect(box).not.toBeChecked();
  await box.check();
  await expect.poll(async () => ((await calls(page, "update_player")).at(-1)?.args.player as { syncLarpFolder: boolean })?.syncLarpFolder).toBe(true);
  await expect(box).toBeChecked();
});

test("sync: after choosing a folder, an unshared player says so and can be shared from Play or the sync settings", async ({ page }) => {
  await expect(page.locator(".panel.play")).toContainText("set a sync folder");
  await page.evaluate(() => (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__.invoke("set_sync", { folder: "Z:\\Sync", machineName: "PC" }));
  await nav(page, "Options");
  await expect(page.locator("#unshared")).toContainText("Zac");
  await nav(page, "Play");
  const play = page.locator(".panel.play");
  await expect(play).toContainText("not shared yet");
  await play.locator("#q-share").click();
  expect((await calls(page, "sync_share")).length).toBe(1);
  await expect(play).not.toContainText("not shared yet");
  await nav(page, "Options");
  await expect(page.locator("#unshared")).toHaveCount(0);
});

test("mods: VISE has its own switch, and what changes loading is said", async ({ page }) => {
  await page.locator(".panel.play").getByText("Manage…").first().click();
  const vise = page.locator("#mods-vise");
  await expect(vise).toContainText("VISE");
  await expect(page.getByText("Mods: None doesn't stop it")).toBeVisible();
  await vise.locator("input").uncheck();
  expect((await calls(page, "mods_set_vise")).at(-1)!.args.on).toBe(false);
  await expect(page.locator("#mods-vise")).toContainText("Off");
});

test("getting started shows until the game folder, a layer and a player are set and the checks have run", async ({ page }) => {
  // Everything is set up but the checks: step 5 sends to Tools.
  const step5 = page.locator("#getting-started .step").nth(4);
  await expect(step5).toContainText("Perform PC and layer checks");
  await step5.getByRole("button", { name: "Tools" }).click();
  await expect(page.locator("main")).toHaveAttribute("data-view", "tools");
  await page.locator("#run-all-checks").click();
  await page.locator("#check-files").click();
  await expect(page.locator('[data-component="DLSS"]')).toBeVisible();
  await nav(page, "Play");
  await expect(page.locator("#getting-started")).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__.invoke("fake_set", { gameExeFound: false }));
  await nav(page, "Tools");
  await nav(page, "Play");
  const g = page.locator("#getting-started");
  await expect(g).toContainText("Choose the game folder");
  await g.getByRole("button", { name: "Options & paths" }).first().click();
  await expect(page.locator("main")).toHaveAttribute("data-view", "paths");
});

test("the folded launch options stay open while choosing, and the while-playing switches are on Play", async ({ page }) => {
  const play = page.locator(".panel.play");
  await play.locator("#q-more summary").click();
  const sel = play.locator("#q-more select").first();
  const value = await sel.locator("option").nth(1).getAttribute("value");
  await sel.selectOption(value!);
  await expect.poll(async () => (await calls(page, "update_player")).length).toBeGreaterThan(0);
  await expect(page.locator("#q-more")).toHaveAttribute("open", "");
  await expect(page.locator("#q-more select").first()).toBeVisible();
  // FPS starts on, minimize off; both saved for the launcher.
  await expect(play.locator("#q-fps")).toBeChecked();
  await play.locator("#q-minimize").check();
  const saved = (await calls(page, "save_launcher_options")).at(-1)!.args;
  expect(JSON.stringify(saved)).toContain('"minimizeWhilePlaying":true');
  await expect(page.locator("#q-minimize")).toBeChecked();
});

test("a profile from a preset carries DLSS 5, and the Play panel says so", async ({ page }) => {
  await nav(page, "Settings");
  await page.locator("#from-preset").click();
  await page.locator('[data-preset="dlss5"]').getByRole("button", { name: "Make this profile" }).click();
  await typeName(page, "Max detail");
  await expect(page.locator("#profile-links")).toBeVisible();
  await expect(page.locator("#pl-reshade")).toHaveValue("install");
  // Pick it for the player: the DLSS 5 select now names the profile as where "on" comes from.
  await nav(page, "Play");
  await page.locator("#q-profile").selectOption("dlss5");
  await expect(page.locator("#q-reshade option").first()).toHaveText("Profile's (On, the layer's ReShade setup)");
});

test("import from other installs makes profiles only from the ticked files", async ({ page }) => {
  await nav(page, "Settings");
  await page.locator("#import-ini").click();
  const rows = page.locator("#ini-table tr[data-ini]");
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText("fps cap 30");
  await page.locator("#ini-make").click();
  expect(await calls(page, "import_profile")).toHaveLength(0);
  await rows.first().locator("input[type=checkbox]").check();
  await rows.first().locator("td input:not([type])").fill("Steady 30 (mine)");
  await page.locator("#ini-make").click();
  const c = await calls(page, "import_profile");
  expect(c).toHaveLength(1);
  expect(c[0].args.name).toBe("Steady 30 (mine)");
  await expect(page.locator(".split .list")).toContainText("Steady 30 (mine)");
});

test("ReShade profiles: made, linked to a settings profile, shaders added, folders opened", async ({ page }) => {
  await nav(page, "Settings");
  await page.locator("#new-reshade").click();
  await page.locator("#rs-empty").click();
  await expect(page.locator("#rs-summary")).toContainText("Strength 1, Style Model A");
  await expect(page.locator("#rs-fast")).toBeChecked();
  await page.locator("#rs-fast").uncheck();
  expect((await calls(page, "reshade_set_fast_start")).at(-1)!.args).toEqual({ id: "dlss-5", on: false });
  await expect(page.locator("#rs-fast")).not.toBeChecked();
  await page.locator("#rs-open").click();
  expect((await calls(page, "open_path")).at(-1)!.args.path).toBe("C:\\L\\reshade-profiles\\dlss-5");
  // A settings profile points at it, and the Play panel shows it.
  await page.locator(".split .list").getByRole("button", { name: "+ New profile" }).click();
  await typeName(page, "High");
  await page.locator("#pl-reshade").selectOption("dlss-5");
  expect(JSON.stringify((await calls(page, "save_profile")).at(-1)!.args)).toContain('"reshade":"dlss-5"');
  await nav(page, "Play");
  await page.locator("#q-profile").selectOption("high");
  await expect(page.locator("#q-reshade option").first()).toHaveText("Profile's (On: DLSS 5)");
  await page.locator("#q-reshade").selectOption("off");
  expect(JSON.stringify((await calls(page, "update_player")).at(-1)!.args)).toContain('"reshade":"off"');
  // Add-ons: the DLSS 5 one from the install, and one of the profile's own.
  await nav(page, "Settings");
  await page.locator('[data-reshade="dlss-5"]').click();
  await expect(page.locator('[data-addon="renodx-dlss5.addon64"]')).toContainText("from the layer");
  await page.locator("#rs-add-addons").click();
  expect((await calls(page, "reshade_add")).at(-1)!.args.what).toBe("addons");
  await page.locator('[data-addon="renodx-dlss5.addon64"] input').uncheck();
  expect((await calls(page, "reshade_set_addon")).at(-1)!.args).toEqual({ id: "dlss-5", name: "renodx-dlss5.addon64", on: false });
  // Nothing shared: no shared-folder buttons. Duplicating opens the copy.
  await expect(page.getByRole("button", { name: /shared/i })).toHaveCount(0);
  await page.locator("#rs-duplicate").click();
  await typeName(page, "DLSS 5 night");
  expect((await calls(page, "reshade_duplicate")).at(-1)!.args).toEqual({ id: "dlss-5", name: "DLSS 5 night" });
  await expect(page.locator("h3").filter({ hasText: "ReShade profile: DLSS 5 night" })).toBeVisible();
  // A settings profile duplicates with its values, options and ReShade link.
  await page.locator(".split .list").getByRole("button", { name: "High" }).click();
  await page.locator("#profile-duplicate").click();
  await typeName(page, "High 2");
  const dup = (await calls(page, "save_profile")).at(-1)!.args as { profile: { id: string; name: string; reshade?: string } };
  expect([dup.profile.id, dup.profile.name, dup.profile.reshade]).toEqual(["high-2", "High 2", "dlss-5"]);
  // The profile's launch options fold stays open when an option in it changes.
  await page.locator("#pl-more summary").click();
  const first = page.locator("#pl-more select").first();
  await first.selectOption({ index: 1 });
  await expect(page.locator("#pl-more")).toHaveAttribute("open", "");
  await expect(page.locator("#pl-more select").first()).toBeVisible();
  // A profile's console: Series S here, and the Play panel shows it under the player's own choice.
  await page.locator("#pl-console").selectOption("series-s");
  expect(JSON.stringify((await calls(page, "save_profile")).at(-1)!.args)).toContain('"console":"series-s"');
  await expect(page.locator("#profile-links")).toHaveClass(/quick-host/);
  await expect(page.locator("h3").filter({ hasText: "Profile: High 2" })).toBeVisible();
});

test("every page's text comes from the locale file: no key shows in its place", async ({ page }) => {
  const key = /\bui\.[a-z][A-Za-z0-9]*\.[a-z0-9_]+/;
  for (const label of ["Play", "Settings", "Layers", "Options & paths", "Tools", "Troubleshooting"]) {
    await nav(page, label);
    await expect(page.locator("main")).not.toBeEmpty();
    expect(await page.locator("body").innerText(), label).not.toMatch(key);
  }
  await nav(page, "Play");
  await page.locator(".panel.play #q-more summary").click();
  await page.locator("button", { hasText: "Saves" }).first().click();
  expect(await page.locator("body").innerText()).not.toMatch(key);
});

test("the schema is read from the layer's own settings.ini, and a file is asked for only when it has none yet", async ({ page }) => {
  await nav(page, "Settings");
  await page.locator("#read-schema").click();
  await expect(page.locator(".toast")).toContainText("12 keys read from D:\\vodka\\data\\7952987A\\settings.ini");
  expect((await calls(page, "set_schema_source"))[0].args.path).toBe("D:\\vodka\\data\\7952987A\\settings.ini");
  expect(await calls(page, "plugin:dialog|open")).toHaveLength(0);
  await page.evaluate(() => (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__.invoke("fake_set", { iniExists: false }));
  await page.locator("#read-schema").click();
  await expect(page.locator(".toast")).toContainText("12 keys read from D:\\picked\\settings.ini");
  const opened = (await calls(page, "plugin:dialog|open"))[0].args.options as { defaultPath: string };
  expect(opened.defaultPath).toBe("D:\\vodka\\data\\7952987A");
  expect((await calls(page, "set_schema_source")).at(-1)!.args.path).toBe("D:\\picked\\settings.ini");
});

test("every key in the layer's settings.ini has a field, and one without a default shows the file's value", async ({ page }) => {
  await nav(page, "Settings");
  await page.locator("main button.b", { hasText: "Zac" }).first().click();
  const main = page.locator("main");
  await expect(main).toContainText("Top of the file (no section)");
  await expect(main.locator(".key", { hasText: "free_text" }).locator("input")).toHaveValue("a,b,c");
});

test("an update comes only from a picked zip, checked first, and a bad one can't be applied", async ({ page }) => {
  await nav(page, "Tools");
  await page.locator("#update-pick").click();
  await expect(page.locator(".modal h3")).toHaveText("Update 1.0.0-rc.1 to 1.0.0-rc.2");
  await expect(page.locator("#update-check")).toHaveClass(/good/);
  await page.locator("#update-apply").click();
  expect((await calls(page, "update_apply"))[0].args.zip).toBe("D:\\dl\\vice-deck-1.0.0-rc.2.zip");
  await page.locator(".modal button", { hasText: "Cancel" }).click();
  await page.evaluate(() => (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__.invoke("fake_set", { zipPick: "D:\\dl\\bad.zip" }));
  await page.locator("#update-pick").click();
  await expect(page.locator("#update-check")).toHaveClass(/bad/);
  await expect(page.locator("#update-apply")).toBeDisabled();
  expect(await calls(page, "update_apply")).toHaveLength(1);
});

test("the NVIDIA shader cache panel moves only the layer you pick and keeps the others", async ({ page }) => {
  await nav(page, "Tools");
  await page.locator("#dxcache-show").click();
  const dx = page.locator("#dxcache");
  await expect(dx).toContainText("Written by VODKA v0.7.0");
  await expect(dx).toContainText("Written by Darner");
  await expect(dx).toContainText("Not seen written by a layer");
  await expect(page.locator("#dxcache-move")).toBeDisabled();
  await dx.locator('input[data-prefix="0002"]').check();
  await page.locator("#dxcache-move").click();
  await expect(page.locator(".modal")).toContainText("11 files (2.1 GB) of Darner");
  await page.locator(".modal button", { hasText: "Move the chosen files out" }).click();
  expect((await calls(page, "dxcache_clear"))[0].args.prefixes).toEqual(["0002"]);
  await expect(dx).not.toContainText("Written by Darner");
  await expect(dx).toContainText("Written by VODKA v0.7.0");
});

test.describe("Layer page", () => {
  test("options found in the layer, its command line and the every-layer opt-out are saved with it", async ({ page }) => {
    await page.evaluate(() => (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__.invoke("fake_set", { config: { ...(window as unknown as { __fake: { state: { config: object } } }).__fake.state.config, globalEnv: [{ line: "LARP_RT=HARDWARE", on: true }] } }));
    await nav(page, "Layers");
    await page.locator("tr", { hasText: "VODKA 0.7.0" }).locator("button", { hasText: "Edit" }).click();
    await page.locator('[data-layer-tab="launch"]').click();
    await expect(page.locator("#env-ini")).toContainText("LARP_RT");
    await page.locator("#layer-found summary").click();
    await page.locator("#found-look").click();
    const owned = page.locator('[data-found-var="LARP_OWNED"]');
    await expect(owned).toContainText("documented");
    await expect(page.locator('[data-found-var="LARP_SECRET_KNOB"]')).toContainText("not documented");
    await owned.locator("input").fill("1");
    await page.locator("#layer-command-line summary").click();
    await page.locator('[data-flag="--stream-budget"] button').click();
    await page.locator("#layer-args").fill("--stream-budget 6000");
    await page.locator("#layer-args").dispatchEvent("input");
    await expect(page.locator("#command-preview")).toContainText("vodka.exe run --execute --stream-budget 6000");
    await page.locator("#layer-every summary").click();
    await page.locator('[data-global="LARP_RT=HARDWARE"] input').uncheck();
    await page.locator("#layer-page button", { hasText: "Save" }).click();
    const inst = (await calls(page, "save_install"))[0].args.install as { foundEnv: Record<string, string>; args: string[]; globalOff: string[] };
    expect(inst.foundEnv).toEqual({ LARP_OWNED: "1" });
    expect(inst.args).toEqual(["--stream-budget 6000"]);
    expect(inst.globalOff).toEqual(["LARP_RT"]);
  });

  test("Files tab finds Frame Warp on this PC and uses it", async ({ page }) => {
    await nav(page, "Layers");
    await page.locator("tr", { hasText: "VODKA 0.7.0" }).locator("button", { hasText: "Edit" }).click();
    await page.locator('[data-layer-tab="files"]').click();
    await page.locator('[data-find="DLSS"]').click();
    await expect(page.locator(".modal")).toContainText("The build Vice Deck knows");
    await page.locator(".modal button", { hasText: /^Use$/ }).click();
    await page.locator("#layer-page button", { hasText: "Save" }).click();
    const inst = (await calls(page, "save_install"))[0].args.install as { fileDirs: Record<string, string> };
    expect(inst.fileDirs).toEqual({ DLSS: "D:\\other\\dlss" });
  });

  test("other ini files get the layer's values; the library is copied in", async ({ page }) => {
    await nav(page, "Layers");
    await page.locator("tr", { hasText: "VODKA 0.7.0" }).locator("button", { hasText: "Edit" }).click();
    await page.locator('[data-layer-tab="inis"]').click();
    await expect(page.locator("#reference")).toContainText("No settings.ini of the layer's own yet");
    await page.locator('[data-ini-key="style"]').fill("modern");
    await page.locator('[data-layer-tab="preload"]').click();
    await expect(page.locator("#layer-library")).toContainText("120 of them are new");
    await page.locator("#library-copy-in").click();
    await expect(page.locator(".toast")).toContainText("120 pipelines copied");
    await page.locator("#layer-page button", { hasText: "Save" }).click();
    const inst = (await calls(page, "save_install"))[0].args.install as { iniValues: Record<string, Record<string, string>> };
    expect(inst.iniValues).toEqual({ "7952987A\\menu_style.ini": { style: "modern" } });
  });
});

test.describe("Prepare", () => {
  type FakeWin = { __fake: { state: { running: unknown; job: unknown }; prepared: Record<string, unknown> } };
  const setStatus = async (page: Page, s: Record<string, unknown>) => {
    await page.evaluate((v) => { Object.assign((window as unknown as FakeWin).__fake.prepared, v); }, s);
    await nav(page, "Tools");
    await nav(page, "Play");
  };
  const step = (id: string, state: string, note = "") => ({ id, state, note });
  const job = async (page: Page, steps: unknown[], ok: boolean | null) => {
    const j = { playerId: "zac", installId: "vodka-070", installName: "VODKA 0.7.0", choice: "quick", steps, stopping: false, ok };
    await page.evaluate((v) => { (window as unknown as FakeWin).__fake.state.job = v; }, j);
    await emit(page, "prepare", j);
  };

  test("the status says whether the layer is ready, and why not", async ({ page }) => {
    const line = page.locator("#prepare-status");
    await expect(line).toContainText("Not prepared yet");
    await setStatus(page, { filled: true });
    await expect(line).toContainText("Needs preparing: no finished preparation on record for this version");
    await setStatus(page, { state: "stale", choice: "quick", date: "2026-12-22T01:00:00", changed: ["the graphics driver changed", "the setting vignette changed"] });
    await expect(line).toContainText("Needs preparing again: the graphics driver changed, the setting vignette changed.");
    await setStatus(page, { state: "ready", changed: [] });
    await expect(line).toContainText("Ready: prepared");
    await expect(page.locator("button", { hasText: "Play as Zac" })).toBeEnabled();
    await setStatus(page, { state: "partly" });
    await page.locator("#prepare-open").click();
    await expect(page.locator('[data-prepare="quick"]')).toHaveText("Continue");
    await expect(page.locator('[data-prepare="full"]')).toHaveText("Run");
    await expect(page.locator("#prepare-no-drawn")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await setStatus(page, { state: "none", noDrawn: true });
    await page.locator("#prepare-open").click();
    await expect(page.locator("#prepare-no-drawn")).toContainText("Full builds them all");
  });

  test("a build with no preparation of its own says so and offers none", async ({ page }) => {
    await setStatus(page, { state: "none", nothing: true });
    await expect(page.locator("#prepare-status")).not.toContainText("Not prepared yet");
    await page.locator("#prepare-open").click();
    await expect(page.locator("#prepare-nothing")).toBeVisible();
    await expect(page.locator("[data-prepare]")).toHaveCount(0);
  });

  test("Quick, Full and single steps each start one job; the NVIDIA fix is offered first", async ({ page }) => {
    await page.locator("#prepare-open").click();
    await expect(page.locator("#prepare-nvprofile")).toContainText("512 MB default");
    await page.locator('[data-prepare="full"]').click();
    expect((await calls(page, "prepare_start"))[0].args).toEqual({ playerId: "zac", installId: "vodka-070", choice: "full" });
    // The window starts no step of its own.
    expect(await calls(page, "tool")).toHaveLength(0);
    await job(page, [step("check", "done")], true);
    await nav(page, "Play");
    await page.locator("#prepare-open").click();
    await page.locator("#prepare-advanced summary").click();
    await page.locator('[data-preload-mode="warm"] button').click();
    expect((await calls(page, "prepare_start"))[1].args.choice).toBe("mode:warm");
  });

  test("the steps show as they go, Stop is one call, and nothing else can start meanwhile", async ({ page }) => {
    await page.locator("#prepare-open").click();
    await page.locator('[data-prepare="quick"]').click();
    await job(page, [step("check", "warned", "Windows pagefile: small"), step("translate:balanced", "running"), step("preload", "waiting")], null);
    await expect(page.locator('#job [data-step="check"]')).toContainText("Windows pagefile: small");
    await expect(page.locator('#job [data-step="translate:balanced"]')).toHaveAttribute("data-state", "running");
    await page.locator("#job-stop").click();
    expect(await calls(page, "stop")).toHaveLength(1);
    await nav(page, "Play");
    await expect(page.locator("#prepare-open")).toBeDisabled();
    await expect(page.locator("button", { hasText: "Play as Zac" })).toBeDisabled();
    await job(page, [step("check", "done"), step("translate:balanced", "stopped"), step("preload", "waiting")], false);
    await expect(page.locator(".toast")).toContainText("didn't finish");
    await expect(page.locator("button", { hasText: "Play as Zac" })).toBeEnabled();
  });

  test("a job still running shows after the window is reloaded", async ({ page }) => {
    await job(page, [step("check", "done"), step("preload", "running")], null);
    await page.locator("nav button.run").click();
    await expect(page.locator("#job")).toContainText("Preparing VODKA 0.7.0");
    await expect(page.locator('#job [data-step="preload"]')).toContainText("Build pipelines");
    await expect(page.locator('#job [data-step="preload"]')).toContainText("Leave its window alone");
    await page.screenshot({ path: "test-results/prepare-running.png" });
  });

  test("a layer with one way to prepare shows one choice", async ({ page }) => {
    await setStatus(page, { state: "none", two: false });
    await page.locator("#prepare-open").click();
    await expect(page.locator('[data-prepare="quick"]')).toHaveCount(1);
    await expect(page.locator('[data-prepare="full"]')).toHaveCount(0);
  });
});

test.describe("For every layer, pipeline library, portable copy, frame-rate details", () => {
  test("every-layer lines are saved from Options & paths", async ({ page }) => {
    await nav(page, "Options");
    await page.locator("#every-layer button", { hasText: "Add a line" }).click();
    await page.locator('#every-layer [data-every="0"] input.mono').fill("LARP_OWNED=1");
    await page.locator("#every-layer-save").click();
    expect((await calls(page, "save_global_env"))[0].args.lines).toEqual([{ line: "LARP_OWNED=1", on: true }]);
  });

  test("Tools shows the library and makes a portable copy", async ({ page }) => {
    await nav(page, "Tools");
    await expect(page.locator("#library")).toContainText("6,410 pipelines");
    await page.locator("#portable-open").click();
    await expect(page.locator("#portable-players")).not.toBeChecked();
    // The shared libraries go with the layers that use them, and are counted.
    const shared = page.locator("#portable-shared"), size = page.locator("#portable-size");
    await expect(shared).toContainText("NVIDIA DLSS (95 MB)");
    await expect(shared.locator(".warn")).toContainText("AMD FSR");
    const before = await size.textContent();
    const layer = page.locator('[data-portable-layer="vodka-070"] input');
    await layer.uncheck();
    await expect(shared).toBeEmpty();
    expect(await size.textContent()).not.toBe(before);
    await layer.check();
    await page.locator("#portable-dest").fill("E:\\ViceDeck-copy");
    await page.locator("#portable-go").click();
    await expect(page.locator(".toast")).toContainText("Done");
    const req = (await calls(page, "portable_make"))[0].args.req as { layers: { id: string; cache: string }[]; players: boolean };
    expect(req.layers).toEqual([{ id: "vodka-070", cache: "small" }]);
    expect(req.players).toBe(false);
  });

  test("Details… after a game shows the draws reading and the charts", async ({ page }) => {
    await page.locator("button", { hasText: "Play as Zac" }).click();
    await page.evaluate(() => { (window as unknown as { __fake: { state: { running: unknown } } }).__fake.state.running = null; });
    await emit(page, "run-ended", {
      mode: "play", playerId: "zac", code: 0, elapsedSecs: 300, summary: "0 h 5 min", backup: null, archived: 0,
      settingsChanges: [], log: "C:\\L\\run.log", notes: [], shaderSummary: null, crash: null, errors: [],
      perf: { avgFps: 30, medianFps: 30, low1Fps: 20, frames: 9000, secs: 300, bound: "cpu", gpuBusy: 60, gpuShare: 0, cpuShare: 100, cappedShare: 0 },
    });
    await page.locator("#perf-details").click();
    await expect(page.locator("#draws-reading")).toContainText("drops about 5.0 FPS for every 1,000 more draws");
    await expect(page.locator("#chart-draws circle")).toHaveCount(20);
    await expect(page.locator("#worst")).toContainText("41.0");
  });
});

test.describe("Quality presets", () => {
  test("a preset writes the player's settings; pressing it again unsets it", async ({ page }) => {
    const presets = page.locator("[data-quality='player.zac']");
    await expect(presets.locator("button")).toHaveCount(4);
    await page.evaluate(() => (window as unknown as { __calls: unknown[] }).__calls.splice(0));
    await presets.locator("[data-preset='quality']").click();
    let sent = await calls(page, "update_player");
    expect((sent.at(-1)!.args.player as { overrides: Record<string, string> }).overrides).toEqual({ upscaler_mode: "quality", draw_scale: "100%", upscaler: "dlss" });
    await expect(presets.locator("[data-preset='quality']")).toHaveAttribute("aria-pressed", "true");
    // No extra button appears.
    await expect(presets.locator("button")).toHaveCount(4);
    await presets.locator("[data-preset='quality']").click();
    sent = await calls(page, "update_player");
    expect((sent.at(-1)!.args.player as { overrides: Record<string, string> }).overrides).toEqual({});
    await expect(presets.locator("[data-preset='quality']")).toHaveAttribute("aria-pressed", "false");
    // The row stays inside its own cell.
    const row = await presets.boundingBox();
    const cell = await presets.locator("xpath=..").boundingBox();
    expect(row!.x + row!.width).toBeLessThanOrEqual(cell!.x + cell!.width + 1);
    await page.locator(".panel.play .quick").first().screenshot({ path: "test-results/quality-presets.png" });
  });

  test("a preset can set launch options and the console too, and undoing it puts them back", async ({ page }) => {
    await page.evaluate(() => {
      const s = (window as unknown as { __fake: { state: { kindDefs: Record<string, { qualityPresets: unknown[] }> } } }).__fake.state;
      s.kindDefs.vodka.qualityPresets.push({ id: "picture", label: "Picture", about: "All of it.", settings: { draw_scale: "100%" }, settingsNvidia: {}, settingsOther: {}, options: { dlss_preset: "J" }, console: "series-s" });
    });
    await page.evaluate(() => (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__.invoke("update_player", { player: { options: { skip_intro: "skip", dlss_preset: "K" }, console: "", overrides: {} } }));
    await nav(page, "Settings");
    await nav(page, "Play");
    const button = page.locator("[data-quality='player.zac'] [data-preset='picture']");
    const last = async () => (await calls(page, "update_player")).at(-1)!.args.player as { overrides: Record<string, string>; options: Record<string, string>; console: string };
    await button.click();
    let p = await last();
    expect([p.overrides, p.options, p.console]).toEqual([{ draw_scale: "100%" }, { skip_intro: "skip", dlss_preset: "J" }, "series-s"]);
    await expect(button).toHaveAttribute("aria-pressed", "true");
    await button.click();
    p = await last();
    expect([p.overrides, p.options, p.console]).toEqual([{}, { skip_intro: "skip", dlss_preset: "K" }, ""]);
    await expect(button).toHaveAttribute("aria-pressed", "false");
  });

  test("PS5 Pro is the one the layer's own version has, with its launch options", async ({ page }) => {
    const as = (consoleProfiles: unknown[]) => page.evaluate((own) => {
      const s = (window as unknown as { __fake: { state: { installs: { consoleProfiles?: unknown[] }[]; kindDefs: Record<string, { consoleProfiles: unknown[] }> } } }).__fake.state;
      s.kindDefs.vodka.consoleProfiles = [{ id: "ps5-pro", label: "PS5 Pro", about: "Newest.", settings: { draw_scale: "50%" }, settingsNvidia: {}, options: { dlss_preset: "J" }, env: {}, minVramGiB: 0 }];
      for (const i of s.installs) i.consoleProfiles = own;
    }, consoleProfiles);
    const last = async () => (await calls(page, "update_player")).at(-1)!.args.player as { overrides: Record<string, string>; options: Record<string, string> };
    const button = page.locator("[data-quality='player.zac'] [data-preset='ps5-pro']");
    const old = { id: "ps5-pro", label: "PS5 Pro", about: "Older.", settings: { draw_scale: "100%" }, settingsNvidia: {}, env: {}, minVramGiB: 0 };
    await as([{ ...old, options: {} }]);
    await nav(page, "Settings");
    await nav(page, "Play");
    await button.click();
    let p = await last();
    expect([p.overrides.draw_scale, p.options.dlss_preset]).toEqual(["100%", undefined]);
    await button.click();
    await as([{ ...old, about: "Newer.", settings: { draw_scale: "50%" }, options: { dlss_preset: "J" } }]);
    await nav(page, "Settings");
    await nav(page, "Play");
    await button.click();
    p = await last();
    expect([p.overrides.draw_scale, p.options.dlss_preset]).toEqual(["50%", "J"]);
    // A type without one of its own takes what the back end lends it, not another type's newest.
    await button.click();
    await as([{ ...old, settings: { frame_rate: "30" }, options: {} }]);
    await page.evaluate(() => {
      const d = (window as unknown as { __fake: { state: { kindDefs: Record<string, { consoleProfiles: unknown[] }> } } }).__fake.state.kindDefs;
      d.other = { ...d.vodka };
      d.vodka.consoleProfiles = [];
    });
    await nav(page, "Settings");
    await nav(page, "Play");
    await button.click();
    p = await last();
    expect([p.overrides.frame_rate, p.options.dlss_preset]).toEqual(["30", undefined]);
  });
});

test("text typed and not saved survives redraws, on Play and in each Options panel", async ({ page }) => {
  await page.locator("#q-more summary").click();
  await page.locator("#q-extra-args").fill("--mine 1");
  await page.locator("#q-extra-env").fill("LARP_THING=1");
  // Coming back to the window draws the page again; the cursor stays in its field.
  const before = (await calls(page, "get_state")).length;
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect.poll(async () => (await calls(page, "get_state")).length).toBeGreaterThan(before);
  await expect(page.locator("#q-extra-args")).toHaveValue("--mine 1");
  await expect(page.locator("#q-extra-env")).toBeFocused();
  // So does another choice on the same page.
  await page.locator("#q-minimize").check();
  await expect(page.locator("#q-extra-env")).toHaveValue("LARP_THING=1");
  await page.locator("#q-extra-save").click();
  await expect.poll(async () => (await calls(page, "save_install")).length).toBe(1);
  expect(JSON.stringify((await calls(page, "save_install"))[0].args)).toContain("--mine 1");

  await nav(page, "Options");
  await page.locator("#every-layer button", { hasText: "Add" }).click();
  await page.locator("#every-layer [data-every] input.mono").last().fill("LARP_KEEP=1");
  await page.locator("#launcher-options #opt-fps").uncheck();
  await page.locator("#launcher-options button", { hasText: "Save" }).click();
  await expect(page.locator(".toast")).toBeVisible();
  await expect(page.locator("#every-layer [data-every] input.mono").last()).toHaveValue("LARP_KEEP=1");
  await page.locator("#every-layer-save").click();
  await expect.poll(async () => JSON.stringify((await calls(page, "save_global_env")).at(-1)?.args ?? "")).toContain("LARP_KEEP=1");
});

test.describe("VODKA 0.9.0", () => {
  type State = { __fake: { state: { installs: { launchOptions?: unknown }[]; config: { installs: { options: Record<string, string> }[] }; kindDefs: Record<string, { launchOptions: unknown[] }>; players: { player: { overrides: Record<string, string> } }[] } } };
  const again = async (page: Page) => { await nav(page, "Settings"); await nav(page, "Play"); };
  const rain = { key: "rain_fix", label: "Rain fix", about: "Rain.", env: "LARP_RAIN_FIX", default: "on", choices: [{ value: "on", label: "On", env: null, gameArgs: [] }, { value: "off", label: "Off", env: "0", gameArgs: [] }] };

  test("a layer is offered its own version's options, and one not set shows the layer's default", async ({ page }) => {
    await page.evaluate((o) => { (window as unknown as State).__fake.state.kindDefs.vodka.launchOptions.push(o); }, rain);
    await again(page);
    await page.locator("#q-more summary").first().click();
    await expect(page.locator("#q-opt-rain_fix option").first()).toHaveText("Layer's (On by default)");
    await expect(page.locator("#q-opt-resolution option").first()).toHaveText("Layer's (2560 × 1440)");
    // An older layer brings the options of its version along.
    await page.evaluate((o) => { (window as unknown as State).__fake.state.installs[0].launchOptions = [{ ...o, default: "off" }]; }, rain);
    await again(page);
    await expect(page.locator("#q-opt-rain_fix option").first()).toHaveText("Layer's (Off by default)");
    await expect(page.locator("#q-opt-resolution")).toHaveCount(0);
  });

  test("DLSS INT8 is suggested for Ray Reconstruction on an RTX 30, not on newer cards or once it is on", async ({ page }) => {
    const card = (name: string) => page.addInitScript((n) => { (window as unknown as { __gpu: unknown }).__gpu = { name: n, vendor: "nvidia", vramGib: 8 }; }, name);
    const setUp = async () => {
      await page.goto("/tests/ui/harness.html");
      await page.evaluate(() => {
        const s = (window as unknown as State).__fake.state;
        s.kindDefs.vodka.launchOptions.push({ key: "dlss_int8", label: "DLSS INT8", about: "", env: "LARP_DLSS_INT8", group: "advanced", choices: [{ value: "off", label: "Off", env: "off", gameArgs: [] }, { value: "auto-precision", label: "Auto, precision", env: "auto-precision", gameArgs: [] }] });
        s.players[0].player.overrides.ray_reconstruction = "on";
      });
      await again(page);
    };
    await card("NVIDIA GeForce RTX 3070 Laptop GPU");
    await setUp();
    await expect(page.locator("#q-int8")).toContainText("DLSS INT8 set to Auto, precision");
    await page.locator("#q-int8 button").click();
    await expect.poll(async () => ((await calls(page, "update_player")).at(-1)?.args.player as { options: Record<string, string> } | undefined)?.options.dlss_int8).toBe("auto-precision");
    await expect(page.locator("#q-int8")).toHaveCount(0);
    await card("NVIDIA GeForce RTX 5070 Ti");
    await setUp();
    await expect(page.locator(".panel.play")).toBeVisible();
    await expect(page.locator("#q-int8")).toHaveCount(0);
  });

  test("the layer's own DLSS 5 controls are in the DLSS 5 dialog, with the video memory they take", async ({ page }) => {
    const key = (k: string, values: string[]) => ({ key: k, section: "picture", label: k, description: "About it.", values, valuesText: "", takesEffect: "", env: null, templateValue: "default" });
    const open = async () => { await nav(page, "Tools"); await page.locator("#open-dlss5").click(); };
    await open();
    await expect(page.locator("#dlss5-own")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await page.evaluate((k) => { (window as unknown as { __keys: unknown }).__keys = k; }, [key("neural_rendering", ["default", "off", "on"]), key("neural_rendering_passes", ["default", "1x", "2x", "3x"]), key("neural_rendering_style", ["default", "natural", "standard", "cinematic"])]);
    await open();
    await expect(page.locator("#dlss5-own [data-neural]")).toHaveCount(3);
    // 260 + 160 × (2560 × 1440 / 1920 × 1080) = 544 MB.
    await expect(page.locator("#dlss5-own-vram")).toHaveText("Off. On, it would take about 0.5 GB of video memory at 2560 × 1440.");
    await page.locator('[data-neural="neural_rendering"]').selectOption("on");
    await expect(page.locator("#dlss5-own-vram")).toHaveText("About 0.5 GB of video memory at 2560 × 1440.");
    await page.locator('[data-neural="neural_rendering_passes"]').selectOption("2x");
    await expect(page.locator("#dlss5-own-vram")).toHaveText("About 1.1 GB of video memory at 2560 × 1440.");
    const p = (await calls(page, "update_player")).at(-1)!.args.player as { overrides: Record<string, string> };
    await page.locator("#dlss5-own").screenshot({ path: "test-results/dlss5-own.png" });
    expect(p.overrides).toEqual({ neural_rendering: "on", neural_rendering_passes: "2x" });
    await page.locator('[data-neural="neural_rendering"]').selectOption("");
    await expect(page.locator("#dlss5-own-vram")).toContainText("Off. On, it would take");
  });
});
