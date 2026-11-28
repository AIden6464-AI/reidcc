"""A TUI in a ConPTY, its output fed to a pyte screen: what the TUI flows (tui_chat_flow.py) read and type
into. Moved out of tui_parity.py when the Python app was retired (SPEC-0.2.7 Stage 1)."""

import subprocess
import threading
import time

import pyte
from winpty import PtyProcess


class Term:
    """One TUI in a ConPTY, its output fed to a pyte screen."""

    def __init__(self, argv, cwd, env, cols, rows):
        self.cols, self.rows = cols, rows
        self.screen = pyte.Screen(cols, rows)
        self.stream = pyte.Stream(self.screen)
        self.lock = threading.Lock()
        self.last = time.time()
        self.chunks = 0
        self.proc = PtyProcess.spawn(argv, cwd=cwd, env=env, dimensions=(rows, cols))
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        while True:
            try:
                data = self.proc.read(65536)
            except (EOFError, OSError):
                break
            if not data:
                if not self.proc.isalive():
                    break
                time.sleep(0.01)
                continue
            with self.lock:
                self.stream.feed(data)
                self.last = time.time()
                self.chunks += 1

    def send(self, s):
        if self.proc.isalive():
            self.proc.write(s)

    def text(self):
        with self.lock:
            return "\n".join(self.screen.display)

    def settle(self, quiet=0.3, first=3.0, timeout=20.0, since=None):
        """Wait for output after `since` (up to `first` s), then for `quiet` s without output; and
        while the Codex sign-in check still says checking…, keep waiting for its redraw.
        Every key repaints, so `first` only runs out when the machine is busy; at 1 s a slow
        repaint was snapshotted before it came (a stale screen, seen under load)."""
        start = time.time()
        n0 = since if since is not None else self.chunks
        while time.time() - start < first and self.chunks == n0 and self.proc.isalive():
            time.sleep(0.02)
        while time.time() - start < timeout:
            if time.time() - self.last >= quiet and ("checking…" not in self.text() or time.time() - start > 15):
                return
            time.sleep(0.02)

    def until(self, text, timeout=60.0):
        start = time.time()
        while time.time() - start < timeout:
            if text in self.text():
                return True
            time.sleep(0.05)
        return False

    def wait_exit(self, timeout=30.0):
        start = time.time()
        while self.proc.isalive() and time.time() - start < timeout:
            time.sleep(0.05)
        time.sleep(0.3)  # the last output
        return None if self.proc.isalive() else self.proc.exitstatus

    def snapshot(self):
        with self.lock:
            rows = []
            for y in range(self.rows):
                line = self.screen.buffer[y]
                rows.append([(line[x].data, line[x].fg, line[x].bg, line[x].bold, line[x].reverse,
                              line[x].underscore, line[x].italics) for x in range(self.cols)])
            return rows

    def kill(self):
        if self.proc.isalive():
            subprocess.run(["taskkill", "/F", "/T", "/PID", str(self.proc.pid)], capture_output=True)
