"""Ctrl+C twice in a Reidcc TUI, in a console of its own (SPEC-0.2.7 Stage 3: the fast-exit check).

Run with a Python that has pywin32 (the system one, not rs\\tests\\.venv). The result goes to argv[3]
as the exit code, because attaching to the child's console takes away the console this script printed to.

    python ctrl_c_probe.py <reid.exe> <chat id> <result file>
"""
import subprocess
import sys
import time

reid, chat, result = sys.argv[1:4]
child = subprocess.Popen([reid, "--chat", "--resume", chat], subprocess.CREATE_NEW_CONSOLE)
time.sleep(6)  # the TUI draws, then this process takes over its console's input

import win32con        # noqa: E402
import win32console    # noqa: E402
import win32file       # noqa: E402

win32console.FreeConsole()
win32console.AttachConsole(child.pid)
handle = win32file.CreateFile("CONIN$", win32con.GENERIC_READ | win32con.GENERIC_WRITE,
                              win32con.FILE_SHARE_READ | win32con.FILE_SHARE_WRITE, None, win32con.OPEN_EXISTING, 0, None)
input_ = win32console.PyConsoleScreenBufferType(handle)
records = []
for _ in range(2):  # twice, as the key is meant to be pressed
    for down in (True, False):
        record = win32console.PyINPUT_RECORDType(win32console.KEY_EVENT)
        record.KeyDown, record.RepeatCount = down, 1
        record.Char = "\x03" if down else "\x00"
        record.VirtualKeyCode = 0x43
        record.ControlKeyState = win32con.LEFT_CTRL_PRESSED
        records.append(record)
input_.WriteConsoleInput(records)
try:
    code = child.wait(15)
except subprocess.TimeoutExpired:
    child.kill()
    code = -1
open(result, "w").write(str(code))
