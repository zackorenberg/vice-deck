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
