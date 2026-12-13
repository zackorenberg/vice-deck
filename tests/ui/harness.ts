// The launcher's UI with a fake back end (Tauri's own IPC mock). Tests drive the page and read
// `window.__calls`; `window.__emit` sends back-end events; `window.__fake` changes the answers.
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { fakeState, Fake } from "./fake";

const fake: Fake = fakeState();
const calls: { cmd: string; args: Record<string, unknown> }[] = [];
const w = window as unknown as Record<string, unknown>;
w.__calls = calls;
w.__fake = fake;
w.__emit = emit;

mockIPC(
  (cmd, args) => {
    const a = (args ?? {}) as Record<string, unknown>;
    if (!cmd.startsWith("plugin:event")) calls.push({ cmd, args: a });
    return fake.handle(cmd, a);
  },
  { shouldMockEvents: true },
);

// Optional: start on a given screen (?config=… is read by fake.ts).
await import("/src/main.ts");
