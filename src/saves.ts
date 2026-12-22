// Sync between PCs, and a player's saves: live slots, archived saves, backups and sessions.
import { api, type Check, type Player, type PlayerCard, type SyncStatus } from "./api";
import { checkRow, detailsDialog } from "./details";
import { t as tr } from "./i18n";
import { checkResults, installOf, refresh, S, startRun } from "./main";
import { ask, askText, btn, closeModal, field, form, formSaved, h, mins, modal, pathInput, pct, run, toast } from "./ui";

// ---------- sync ----------
const SYNC_LABEL: Record<string, string> = {
  inSync: tr("ui.common.in_sync"), ahead: tr("ui.common.saves_to_send"), newer: tr("ui.common.newer_saves"), pushPending: tr("ui.common.send_pending"),
  staleOwnLock: tr("ui.common.lock_left_on_this_pc"), lockedOther: tr("ui.common.playing_elsewhere"), playingHere: tr("ui.common.playing_here"),
  waiting: tr("ui.common.saves_arriving"), conflict: tr("ui.common.conflict"), unreachable: tr("ui.common.folder_unreachable"),
};
export function syncLabel(s: SyncStatus) {
  return s.state === "lockedOther" && s.lockMachine ? tr("ui.syncLabel.playing_on", { lockMachine: s.lockMachine }) : SYNC_LABEL[s.state] ?? s.state;
}
export const when = (t: string) => (t ? new Date(t).toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "");

/** Play: a synced player checks the folder and takes the lock first (up to ~20 s). */
/** The checks turned on for before Play; true to go on. A failed check asks "Play anyway?". */
async function preflight(p: Player): Promise<boolean> {
  modal(h("h2", {}, tr("ui.preflight.checking_your_pc")), h("p", { class: "muted" }, tr("ui.preflight.the_checks_turned_on_under_options")), h("div", { class: "spinner" }));
  let res: Check[];
  try {
    res = await api.checks([], installOf(p)?.id, true);
  } finally {
    closeModal();
  }
  for (const c of res) checkResults[c.id] = c;
  const bad = res.filter((c) => c.status === "bad");
  if (!bad.length) return true;
  return new Promise((resolve) => {
    const done = (v: boolean) => { closeModal(); resolve(v); };
    modal(h("h2", {}, tr("ui.preflight.before_you_play")), ...bad.map((c) => checkRow(c, installOf(p)?.id)),
      h("p", { class: "muted small" }, tr("ui.preflight.fix_it_here_or_under_tools")),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.preflight.cancel"), () => done(false)), btn(tr("ui.preflight.play_anyway"), () => done(true), "b primary")));
  });
}

export async function playFlow(c: PlayerCard) {
  const p = c.player;
  if (!(await preflight(p))) return;
  if (!p.syncId) return startRun(() => api.play(p.id));
  modal(h("h2", {}, tr("ui.playFlow.starting", { name: p.name })), h("p", {}, tr("ui.playFlow.checking_the_sync_folder_and_taking")), h("div", { class: "spinner" }));
  let r;
  try {
    r = await api.syncPrepare(p.id);
  } catch (e) {
    closeModal();
    throw e;
  }
  if (!r.ready) {
    await refresh();
    return syncDialog(p, r.status);
  }
  closeModal();
  await startRun(() => api.play(p.id));
  if (r.notes.length) toast(r.notes.join(" "));
}

export function syncPanel(c: PlayerCard) {
  const s = c.sync!;
  const p = c.player;
  return h("div", { class: `syncpanel s-${s.state}` },
    h("span", {}, h("b", {}, syncLabel(s)), s.state === "inSync" ? null : h("span", { class: "muted" }, ` ${s.detail}`)),
    h("span", { class: "spacer" }),
    s.state === "conflict" || s.state === "lockedOther" || s.state === "unreachable" ? btn(tr("ui.syncPanel.details"), () => syncDialog(p, s)) : null,
    btn(tr("ui.syncPanel.sync_now"), () => syncNowFlow(p), "b", { disabled: !!S.running }),
    btn(tr("ui.syncPanel.history"), () => syncHistory(p)));
}

/** Sync now; a conflict found on the way opens the keep-which-side dialog. */
async function syncNowFlow(p: Player) {
  try {
    const r = await api.syncNow(p.id);
    await refresh();
    return r;
  } catch (e) {
    await refresh();
    const s = S.players.find((x) => x.player.id === p.id)?.sync;
    if (s?.state === "conflict") return syncDialog(p, s);
    throw e;
  }
}

/** Why Play can't go ahead, and what to do about it. */
function syncDialog(p: Player, s: SyncStatus) {
  const retry = btn(tr("ui.syncDialog.retry"), () => { closeModal(); const c = S.players.find((x) => x.player.id === p.id); if (c) return playFlow(c); });
  const later = btn(tr("ui.syncDialog.decide_later"), closeModal);
  if (s.state === "conflict") {
    const names = [...new Set(s.sides.flatMap((x) => x.slots.map((y) => y.name)))].sort();
    const head = h("tr", {}, h("th", {}, tr("ui.syncDialog.slot")), ...s.sides.map((x) => h("th", {}, x.thisPc && x.id === "local" ? tr("ui.syncDialog.this_pc", { machine: x.machine }) : `${x.machine}${x.created ? ` · ${when(x.created)}` : ""}`)));
    const rows = names.map((n) => h("tr", {}, h("td", {}, n), ...s.sides.map((x) => {
      const y = x.slots.find((z) => z.name === n);
      const differs = new Set(s.sides.map((o) => o.slots.find((z) => z.name === n)?.hash ?? "")).size > 1;
      return h("td", { class: differs ? "differs" : "" }, y ? `${y.title ?? "?"} · ${pct(y.percent)}` : h("span", { class: "muted" }, "—"));
    })));
    const furthest = h("tr", {}, h("td", {}, h("b", {}, tr("ui.syncDialog.furthest_save"))), ...s.sides.map((x) => h("td", {}, h("b", {}, pct(x.furthest)))));
    modal(h("h2", {}, tr("ui.syncDialog.choose_which_saves_to_keep", { name: p.name })),
      h("p", {}, tr("ui.syncDialog.both_this_pc_and_another_pc")),
      h("table", { class: "conflict" }, h("thead", {}, head), h("tbody", {}, ...rows, furthest)),
      h("div", { class: "row" }, h("span", { class: "spacer" }), later,
        ...s.sides.map((x) => btn(tr("ui.syncDialog.keep_saves", { v0: x.suggested ? "★ " : "", v1: x.id === "local" ? tr("ui.syncDialog.this_pc_s") : tr("ui.syncDialog.machine_s", { machine: x.machine }) }), async () => {
          const r = await api.syncResolve(p.id, x.id); closeModal(); await refresh(); return r;
        }, x.suggested ? "b primary" : "b"))),
      h("p", { class: "muted small" }, tr("ui.syncDialog.marks_the_side_with_the_furthest")));
    return;
  }
  if (s.state === "lockedOther") {
    const confirmBox = h("input", { placeholder: tr("ui.syncDialog.type_the_player_s_name"), style: "flex:1;min-width:220px" }) as HTMLInputElement;
    modal(h("h2", {}, tr("ui.syncDialog.is_in_use", { name: p.name })), h("p", {}, s.detail),
      h("p", { class: "muted" }, tr("ui.syncDialog.only_one_pc_can_play_a")),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.syncDialog.close"), closeModal), retry),
      h("h3", {}, tr("ui.syncDialog.force_unlock")),
      h("p", { class: "muted small" }, tr("ui.syncDialog.only_if_crashed_or_lost_its", { v0: s.lockMachine || tr("ui.syncDialog.the_other_pc") })),
      h("div", { class: "row" }, confirmBox, btn(tr("ui.syncDialog.force_unlock"), async () => { const r = await api.syncForceUnlock(p.id, confirmBox.value); closeModal(); await refresh(); return r; }, "b danger")));
    return;
  }
  if (s.state === "unreachable") {
    modal(h("h2", {}, tr("ui.syncDialog.sync_folder_unreachable")), h("p", {}, s.detail),
      h("p", { class: "muted" }, tr("ui.syncDialog.a_synced_player_can_t_start")),
      h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.syncDialog.close"), closeModal),
        btn(tr("ui.syncDialog.stop_syncing_this_player"), async () => { if (!await ask(tr("ui.syncDialog.stop_syncing_on_this_pc_its", { name: p.name }))) return; await api.syncStop(p.id); closeModal(); await refresh(); return tr("ui.syncDialog.sync_stopped_for_this_player"); }), retry));
    return;
  }
  modal(h("h2", {}, s.state === "waiting" ? tr("ui.syncDialog.saves_still_arriving") : tr("ui.syncDialog.can_t_start_yet")), h("p", {}, s.detail),
    h("div", { class: "row" }, h("span", { class: "spacer" }), btn(tr("ui.syncDialog.close"), closeModal), retry));
}

async function syncHistory(p: Player) {
  const items = await api.syncHistory(p.id);
  const kind: Record<string, string> = { session: tr("ui.syncHistory.session"), share: tr("ui.syncHistory.shared"), resolve: tr("ui.syncHistory.conflict_resolved"), "sync-now": tr("ui.syncHistory.sync_now") };
  modal(h("div", { class: "modal-head" }, h("h2", {}, tr("ui.syncHistory.sync_history", { name: p.name })), h("span", { class: "spacer" }), btn(tr("ui.syncHistory.close"), closeModal)),
    items.length
      ? h("table", { class: "hist" },
        h("thead", {}, h("tr", {}, h("th", {}, tr("ui.syncHistory.when")), h("th", {}, tr("ui.syncHistory.pc")), h("th", {}, tr("ui.syncHistory.what")), h("th", {}, tr("ui.syncHistory.session")), h("th", {}, tr("ui.syncHistory.furthest")))),
        h("tbody", {}, ...items.map((i) => h("tr", { class: i.isBase ? "base" : "" },
          h("td", {}, when(i.manifest.created), i.isBase ? h("span", { class: "badge" }, tr("ui.syncHistory.this_pc_s_saves")) : null),
          h("td", {}, i.manifest.machine, i.thisPc ? h("span", { class: "muted" }, tr("ui.syncHistory.this_pc")) : null),
          h("td", {}, kind[i.manifest.kind] ?? i.manifest.kind, h("div", { class: "muted small" }, i.manifest.summary)),
          h("td", {}, i.manifest.sessionStart ? `${when(i.manifest.sessionStart)} → ${i.manifest.sessionEnd ? new Date(i.manifest.sessionEnd).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "?"}` : ""),
          h("td", {}, pct(i.manifest.furthest))))))
      : h("p", { class: "muted" }, tr("ui.syncHistory.nothing_in_the_sync_folder_yet")));
}

export async function shareFlow(p: Player) {
  await api.syncShare(p.id);
  closeModal();
  await refresh();
  return tr("ui.shareFlow.is_now_in_the_sync_folder", { name: p.name });
}

export function syncSection(p: Player): HTMLElement[] {
  if (!S.config.syncFolder) return [h("h3", {}, tr("ui.syncSection.sync")), h("p", { class: "muted small" }, tr("ui.syncSection.sync_is_off_choose_a_sync"))];
  if (!p.syncId) return [h("h3", {}, tr("ui.syncSection.sync")), h("p", { class: "muted small" }, tr("ui.syncSection.shares_only_this_player_s_game")),
    h("div", { class: "row" }, btn(tr("ui.syncSection.share_this_player"), () => shareFlow(p), "b primary"))];
  return [h("h3", {}, tr("ui.syncSection.sync")), h("p", { class: "muted small" }, tr("ui.syncSection.synced_as", { syncId: p.syncId })),
    h("div", { class: "row" },
      btn(tr("ui.syncSection.sync_now"), () => { closeModal(); return syncNowFlow(p); }),
      btn(tr("ui.syncSection.history"), () => syncHistory(p)),
      btn(tr("ui.syncSection.stop_syncing"), async () => { if (!await ask(tr("ui.syncSection.stop_syncing_on_this_pc_its", { name: p.name }))) return; await api.syncStop(p.id); closeModal(); await refresh(); return tr("ui.syncSection.sync_stopped_for_this_player"); }))];
}

export function viewSync(m: HTMLElement) {
  const d = form("sync", { folder: S.config.syncFolder, name: S.config.machineName });
  const name = h("input", { value: d.name, oninput: (e: Event) => (d.name = (e.target as HTMLInputElement).value) });
  m.append(h("h3", {}, tr("ui.sync.sync_between_pcs_optional")),
    h("div", { class: "panel" },
      h("p", { class: "muted small" }, tr("ui.sync.off_until_you_choose_a_folder")),
      field(tr("ui.sync.sync_folder"), ...pathInput(d.folder, (v) => (d.folder = v), false, undefined, true)), field(tr("ui.sync.this_pc_s_name"), name),
      h("div", { class: "row" },
        S.config.syncFolder ? btn(tr("ui.sync.turn_sync_off"), async () => { if (!await ask(tr("ui.sync.turn_sync_off_on_this_pc"))) return; await api.setSync("", d.name); formSaved("sync"); await refresh(); return tr("ui.sync.sync_is_off"); }) : null,
        h("span", { class: "spacer" }),
        btn(tr("ui.sync.open_sync_log"), () => api.open(`${S.root}\\logs\\sync.log`)),
        btn(tr("ui.sync.save"), async () => { await api.setSync(d.folder, d.name); formSaved("sync"); await refresh(); return d.folder ? tr("ui.sync.sync_folder_saved_now_share_a") : tr("ui.sync.sync_is_off"); }, "b primary"))));
  if (!S.config.syncFolder) return;
  const unshared = S.players.filter((x) => !x.player.syncId);
  if (unshared.length) {
    m.append(h("h3", {}, tr("ui.sync.players_on_this_pc_not_in")), h("div", { class: "panel", id: "unshared" },
      h("p", { class: "muted small" }, tr("ui.sync.sync_copies_only_shared_players_share")),
      ...unshared.map((x) => h("div", { class: "row" }, h("span", { class: "dot", style: `background:${x.player.color}` }), h("span", {}, x.player.name),
        h("span", { class: "muted small" }, x.saves ? tr("ui.sync.n_saves", { n: x.saves }) : tr("ui.sync.no_saves_yet")), h("span", { class: "spacer" }),
        btn(tr("ui.sync.share"), () => shareFlow(x.player), "b primary", { "data-share": x.player.id })))));
  }
  const list = h("div", {}, h("p", { class: "muted" }, tr("ui.sync.reading_the_sync_folder")));
  m.append(h("h3", {}, tr("ui.sync.shared_players_in_the_sync_folder")), h("div", { class: "panel" }, list));
  void api.syncRemote().then((rs) => {
    const unlinked = S.players.filter((x) => !x.player.syncId);
    list.replaceChildren(rs.length
      ? h("table", {}, h("thead", {}, h("tr", {}, h("th", {}, tr("ui.sync.player")), h("th", {}, tr("ui.sync.latest")), h("th", {}, tr("ui.sync.on_this_pc")), h("th", {}))),
        h("tbody", {}, ...rs.map((r) => {
          const local = S.players.find((x) => x.player.syncId === r.syncId);
          const target = h("select", {}, h("option", { value: "" }, tr("ui.sync.as_a_new_player")), ...unlinked.map((x) => h("option", { value: x.player.id }, tr("ui.sync.into_player", { name: x.player.name })))) as HTMLSelectElement;
          return h("tr", {},
            h("td", {}, r.name, h("div", { class: "muted small" }, tr("ui.sync.shared_by", { createdBy: r.createdBy }))),
            h("td", {}, r.latest ? `${r.latest.machine} · ${when(r.latest.created)} · ${pct(r.latest.furthest)}` : tr("ui.sync.no_saves_yet"), r.lockedBy ? h("div", { class: "muted small" }, tr("ui.sync.playing_on", { lockedBy: r.lockedBy })) : null),
            h("td", {}, local ? local.player.name : h("span", { class: "muted" }, tr("ui.sync.not_joined"))),
            h("td", {}, local ? null : h("span", { class: "row" }, target, btn(tr("ui.sync.join"), async () => {
              const id = await api.syncJoin(r.syncId, target.value || undefined);
              await api.selectPlayer(id);
              await refresh();
              return tr("ui.sync.joined_the_saves_come_in_when");
            }, "b primary"))));
        })))
      : h("p", { class: "muted" }, tr("ui.sync.no_shared_players_yet_share_one")));
  }).catch((e) => list.replaceChildren(h("p", { class: "warn" }, String(e))));
}

// ---------- archive ----------
let showAuto = false;
export async function openArchive(playerId: string, tab: "saves" | "backups" | "slots" | "sessions" = "saves") {
  const A = await api.archive(playerId);
  const body = h("div");
  const others = S.players.filter((x) => x.player.id !== playerId);
  /** The name a locked player asks for, undefined for one that isn't locked, null = cancelled. */
  const confirmName = async () => (A.player.locked ? askText(tr("ui.openArchive.is_locked_type_the_name_to", { name: A.player.name })) : undefined);
  const renderSaves = () => {
    body.replaceChildren();
    body.append(h("div", { class: "row" },
      h("label", { class: "inline" }, h("input", { type: "checkbox", checked: showAuto, onchange: (e: Event) => { showAuto = (e.target as HTMLInputElement).checked; renderSaves(); } }), tr("ui.openArchive.show_autosaves")),
      h("span", { class: "spacer" }), btn(tr("ui.openArchive.open_library_folder"), () => api.open(A.libraryDir))));
    const items = A.items.filter((i) => showAuto || !i.autosave);
    const groups = new Map<string, typeof items>();
    for (const i of [...items].sort((a, b) => a.order - b.order || b.entry.info.saved.localeCompare(a.entry.info.saved))) {
      if (!groups.has(i.group)) groups.set(i.group, []);
      groups.get(i.group)!.push(i);
    }
    if (!items.length) body.append(h("p", { class: "muted" }, tr("ui.openArchive.no_archived_saves_yet_they_are")));
    for (const [g, list] of groups) {
      body.append(h("h3", {}, g));
      const t = h("table", { class: "saves" },
        h("colgroup", {}, h("col"), h("col", { style: "width:70px" }), h("col", { style: "width:92px" }), h("col", { style: "width:132px" }), h("col", { style: "width:250px" })),
        h("tr", {}, ...[tr("ui.openArchive.mission"), "%", tr("ui.openArchive.slot"), tr("ui.openArchive.saved"), ""].map((x) => h("th", {}, x))));
      for (const i of list) {
        const inf = i.entry.info;
        const own = Number(inf.slot.slice(4));
        t.append(h("tr", {},
          h("td", {}, inf.title ?? "?", i.autosave ? h("span", { class: "badge auto" }, tr("ui.badge.autosave")) : null, i.inSlot ? h("span", { class: "badge slot" }, tr("ui.badge.in_slot", { slot: i.inSlot })) : null,
            i.pinned ? h("span", { class: "badge" }, tr("ui.badge.pinned")) : null, i.note ? h("div", { class: "muted small" }, i.note) : null),
          h("td", {}, pct(inf.percent)), h("td", {}, inf.slot),
          h("td", { class: "small" }, inf.saved.replace("T", " ").slice(0, 16), inf.install ? h("div", { class: "muted" }, inf.install) : null),
          h("td", {}, h("div", { class: "row" },
            btn(tr("ui.openArchive.restore"), async () => {
              const s = await askText(tr("ui.openArchive.restore_into_which_slot_number_its", { title: inf.title, own: own }), String(own), tr("ui.openArchive.restore"));
              if (s === null || s.trim() === "") return;
              const n = Number(s);
              if (!Number.isInteger(n) || n < 0 || n > 99) return tr("ui.openArchive.not_a_slot_number");
              const name = await confirmName();
              if (name === null) return;
              const r = await api.restoreSave(playerId, i.entry.id, n === own ? null : n, name);
              await openArchive(playerId);
              return r;
            }),
            btn(i.pinned ? tr("ui.openArchive.unpin") : tr("ui.openArchive.pin"), async () => { await api.setSaveNote(playerId, i.entry.id, undefined, !i.pinned); await openArchive(playerId); }),
            btn(tr("ui.openArchive.note"), async () => { const n = await askText(tr("ui.openArchive.note"), i.note, tr("ui.paths.save")); if (n !== null) { await api.setSaveNote(playerId, i.entry.id, n); await openArchive(playerId); } }),
            others.length
              ? h("select", { onchange: (e: Event) => { const to = (e.target as HTMLSelectElement).value; if (to) void run(async () => { await api.copySave(playerId, i.entry.id, to); return tr("ui.openArchive.copied_into_the_other_player_s"); }); } },
                h("option", { value: "" }, tr("ui.openArchive.copy_to")), ...others.map((o) => h("option", { value: o.player.id }, o.player.name)))
              : null,
            btn(tr("ui.openArchive.folder"), () => api.open(i.entry.dir))))));
      }
      body.append(t);
    }
    if (A.unmatched.length) {
      body.append(h("h3", {}, tr("ui.openArchive.not_in_the_chapter_list")));
      for (const mission of A.unmatched) {
        body.append(h("div", { class: "row" }, h("span", {}, mission), h("span", { class: "spacer" }),
          h("select", { onchange: (e: Event) => { const c = (e.target as HTMLSelectElement).value; if (c) void run(async () => { await api.assignChapter(mission, c); await openArchive(playerId); }); } },
            h("option", { value: "" }, tr("ui.openArchive.assign_to_chapter")), ...A.chapters.map((c) => h("option", { value: c }, c)))));
      }
    }
  };
  const renderBackups = () => {
    body.replaceChildren(h("div", { class: "row" }, h("span", { class: "muted" }, tr("ui.openArchive.newest_kept_plus_pinned_ones", { backupKeep: S.config.backupKeep })), h("span", { class: "spacer" }), btn(tr("ui.openArchive.open_backups_folder"), () => api.open(A.backupsDir))));
    const t = h("table", {}, h("tr", {}, h("th", {}, tr("ui.openArchive.zip")), h("th", {}, tr("ui.openArchive.size")), h("th", {})));
    for (const [name, size, pinned] of A.backups) {
      t.append(h("tr", {}, h("td", {}, name, pinned ? h("span", { class: "badge" }, tr("ui.badge.pinned")) : null), h("td", {}, tr("ui.unit.mb", { n: (size / 1048576).toFixed(1) })),
        h("td", {}, h("div", { class: "row" },
          btn(pinned ? tr("ui.openArchive.unpin") : tr("ui.openArchive.pin"), async () => { await api.pinBackup(playerId, name, !pinned); await openArchive(playerId, "backups"); }),
          btn(tr("ui.openArchive.restore_whole_folder"), async () => {
            if (!await ask(tr("ui.openArchive.replace_s_saves_folder_with_the", { name: A.player.name, name2: name }))) return;
            const typed = await confirmName();
            if (typed === null) return;
            const r = await api.restoreBackup(playerId, name, typed);
            await openArchive(playerId, "backups");
            return r;
          })))));
    }
    body.append(t);
  };
  const renderSlots = () => {
    body.replaceChildren(h("div", { class: "row" }, h("span", { class: "muted small" }, A.savesDir), h("span", { class: "spacer" }), btn(tr("ui.openArchive.open_saves_folder"), () => api.open(A.savesDir))));
    const t = h("table", {}, h("tr", {}, ...[tr("ui.openArchive.slot"), "%", tr("ui.openArchive.title"), tr("ui.openArchive.version")].map((x) => h("th", {}, x))));
    for (const s of A.slots) t.append(h("tr", {}, h("td", {}, s.name), h("td", {}, pct(s.info?.percent)), h("td", {}, s.info?.title ?? "?"), h("td", {}, tr("ui.openArchive.slot_version", { v: s.version }))));
    body.append(t);
  };
  // The open view's button is coloured.
  const tabs: Record<string, [HTMLElement, () => void]> = {};
  const show = (k: string) => {
    for (const [name, [b]] of Object.entries(tabs)) b.classList.toggle("primary", name === k);
    tabs[k][1]();
  };
  // Every session's frame rate, newest first, to compare layers on the same save.
  const renderSessions = () => {
    body.replaceChildren(h("div", { class: "spinner" }));
    void api.perfSessions(playerId).then((list) => {
      if (!list.length) { body.replaceChildren(h("p", { class: "muted" }, tr("ui.sessions.none"))); return; }
      const t = h("table", { id: "sessions" }, h("tr", {}, ...[tr("ui.sessions.when"), tr("ui.perf.avg"), tr("ui.perf.low1"), tr("ui.sessions.length"), ""].map((x) => h("th", {}, x))));
      for (const s of list) {
        const p = s.details.perf;
        t.append(h("tr", {}, h("td", { class: "small" }, s.time), h("td", {}, p ? p.avgFps.toFixed(0) : "?"), h("td", {}, p ? p.low1Fps.toFixed(0) : "?"), h("td", { class: "small" }, p ? mins(Math.round(p.secs)) : ""),
          h("td", {}, h("div", { class: "row" }, btn(tr("ui.details.open"), () => detailsDialog(s.log, s.time)), btn(tr("ui.endedPanel.open_log"), () => api.open(s.log))))));
      }
      body.replaceChildren(h("p", { class: "muted small" }, tr("ui.sessions.about")), t);
    }).catch((e) => body.replaceChildren(h("p", { class: "bad" }, String(e))));
  };
  for (const [k, label, render] of [["slots", tr("ui.openArchive.live_slots"), renderSlots], ["saves", tr("ui.openArchive.all_saves"), renderSaves], ["backups", tr("ui.openArchive.backups"), renderBackups], ["sessions", tr("ui.sessions.tab"), renderSessions]] as const)
    tabs[k] = [btn(label, () => show(k), "b", { "data-tab": k }), render];
  modal(h("div", { class: "row modal-head" }, h("h2", {}, tr("ui.openArchive.saves", { name: A.player.name })), h("span", { class: "spacer" }),
    tabs.slots[0], tabs.saves[0], tabs.backups[0], tabs.sessions[0], btn(tr("ui.openArchive.close"), closeModal)), body);
  show(tab);
}
