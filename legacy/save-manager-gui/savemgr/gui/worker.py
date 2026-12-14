"""Run one long operation at a time on a background thread.  Results come
back through a queue that the Tk main loop polls (Tk is not thread-safe)."""
from __future__ import annotations

import queue
import threading
import traceback


class Worker:
    def __init__(self, root, poll_ms: int = 100):
        self.root = root
        self.poll_ms = poll_ms
        self.q = queue.Queue()
        self.busy = False
        self._poll()

    def run(self, fn, on_done, on_error, on_line=None):
        """fn(say) runs in a thread; say(text) forwards lines to on_line."""
        if self.busy:
            return False
        self.busy = True

        def say(text):
            self.q.put(("line", on_line, text))

        def target():
            try:
                res = fn(say)
            except BaseException as e:  # reported in the UI
                self.q.put(("error", on_error, (e, traceback.format_exc())))
            else:
                self.q.put(("done", on_done, res))

        threading.Thread(target=target, daemon=True).start()
        return True

    def post(self, callback, value):
        """From any thread: call callback(value) on the Tk thread."""
        self.q.put(("call", callback, value))

    def _poll(self):
        try:
            while True:
                kind, cb, val = self.q.get_nowait()
                if kind in ("done", "error"):
                    self.busy = False
                try:
                    if cb is not None:
                        cb(val)
                except Exception:
                    traceback.print_exc()
        except queue.Empty:
            pass
        try:
            self.root.after(self.poll_ms, self._poll)
        except Exception:
            pass
