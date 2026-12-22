// Quality presets that set launch options and the console as well as settings.ini values. While a
// preset is applied, compared or undone they are one list: an option is under `option:<key>`, and
// the console is an option called `console`.
import type { QualityPreset } from "./api";

export type Values = Record<string, string>;
const OPTION = "option:";
const CONSOLE = `${OPTION}console`;

/** Settings and options (with the console among them) as one list; empty ones are left out. */
export function joined(settings: Values, options: Values, consoleValue = ""): Values {
  const out: Values = { ...settings };
  for (const [k, v] of Object.entries({ ...options, console: consoleValue || options.console || "" })) if (v) out[OPTION + k] = v;
  return out;
}

/** The list back in its parts. An option at `default` is one that isn't set. */
export function parts(values: Values): { settings: Values; options: Values; console: string } {
  const settings: Values = {}, options: Values = {};
  for (const [k, v] of Object.entries(values)) {
    if (!k.startsWith(OPTION)) settings[k] = v;
    else if (k !== CONSOLE && v !== "default") options[k.slice(OPTION.length)] = v;
  }
  return { settings, options, console: values[CONSOLE] ?? "" };
}

/** Everything a preset sets. */
export function presetValues(pr: QualityPreset, nvidia: boolean): Values {
  return joined({ ...pr.settings, ...(nvidia ? pr.settingsNvidia : pr.settingsOther) }, pr.options ?? {}, pr.console);
}

/** The preset last chosen for a player or a profile: what it wrote, and the values from before it. */
export type Applied = { id?: string; label: string; prev: Record<string, string | null>; set?: Values };

/** Whether a value is still the one the preset wrote. */
const still = (current: Values, set: Values, k: string) => (current[k] ?? (k.startsWith(OPTION) ? "default" : undefined)) === set[k];
/** The keys the preset still decides: the ones changed since then aren't its any more. */
export const presetKeys = (current: Values, was: Applied | null): string[] => (was?.set ? Object.keys(was.set).filter((k) => still(current, was.set!, k)) : []);

/** The values with a preset taken off: what it wrote goes back, what was changed since stays. */
export function withoutPreset(current: Values, was: Applied): Values {
  const next = { ...current };
  for (const k of presetKeys(current, was)) {
    const v = was.prev[k] ?? null;
    if (v === null) delete next[k]; else next[k] = v;
  }
  return next;
}

/** The values with a preset put on, in place of the one before it, and the record to undo it. */
export function withPreset(current: Values, pr: QualityPreset, set: Values, was: Applied | null): { next: Values; record: Applied } {
  const base = was ? withoutPreset(current, was) : current;
  return { next: { ...base, ...set }, record: { id: pr.id, label: pr.label, set, prev: Object.fromEntries(Object.keys(set).map((k) => [k, base[k] ?? null])) } };
}

/** The preset these values most look like when there is no record of one: at least half of what it
 *  sets, and more than any other. Values at "default" say nothing. */
export function looksLike(current: Values, presets: { pr: QualityPreset; set: Values }[]): { pr: QualityPreset; set: Values } | null {
  const scored = presets.map((x) => ({ x, n: Object.entries(x.set).filter(([k, v]) => v !== "default" && current[k] === v).length })).sort((a, b) => b.n - a.n);
  const [best, next] = scored;
  return best && best.n >= 2 && best.n * 2 >= Object.keys(best.x.set).length && best.n > (next?.n ?? 0) ? best.x : null;
}
