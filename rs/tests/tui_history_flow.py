"""Chat history in the TUI (vision\\Spec\\SPEC-0.2.7.md, Stage 2): `reid --chat --resume` and ctrl+h.

  1  a chat made headlessly on OpenCode, then switched to Codex, reopens with `reid --chat --resume ID`
  2  its asks, replies and the switch divider are on screen, with "reopened"
  3  a follow-up in the reopened view answers (the replayed session resumed)
  4  ctrl+h lists it, typing filters, esc closes; esc again leaves the TUI
  5  the sidecar keeps the title, turns, engines and sids across the reopen

OpenCode and Codex only, so it runs while Claude has no plan. Codex needs ~/.codex; the chats, OpenCode
sessions and Codex threads it makes are deleted.

    python rs\\tests\\tui_history_flow.py
"""
import glob
import json
import os
import shutil
import subprocess
import sys
import time
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
VENV_PY = os.path.join(HERE, ".venv", "Scripts", "python.exe")
try:
    import pyte          # noqa: F401
    import winpty        # noqa: F401
except ImportError:
    if os.path.exists(VENV_PY) and os.path.abspath(sys.executable).lower() != VENV_PY.lower():
        sys.exit(subprocess.call([VENV_PY, os.path.abspath(__file__)] + sys.argv[1:]))
    raise
sys.path.insert(0, HERE)
import guihome          # noqa: E402
from term import Term   # noqa: E402

CODEX_HOME = os.environ.get("CODEX_HOME") or os.path.expanduser("~/.codex")
OC, CX = "h2toc", "h2tcx"
WORD = "STAGE2-TUI"
COLS, ROWS = 120, 40
results = []


def check(name, ok, info=""):
    results.append(bool(ok))
    print("%s  %s%s" % ("ok  " if ok else "FAIL", name, ("" if ok or info == "" else "  " + str(info)[:600])))


def main():
    if not os.path.exists(os.path.join(CODEX_HOME, "auth.json")):
        print("skip  no Codex sign-in in %s" % CODEX_HOME)
        return 0
    real = {f: os.path.getmtime(os.path.join(guihome.REIDCC, f)) for f in ("reid.json", "reid_state.json")}
    root, home = guihome.make_home()
    work = os.path.join(root, "work")
    cfgp = os.path.join(home, "reid.json")
    cfg = json.load(open(cfgp, encoding="utf-8"))
    cfg.pop("open_in", None)
    cfg["profiles"][OC] = {"engine": "opencode"}
    cfg["profiles"][CX] = {"engine": "codex"}
    json.dump(cfg, open(cfgp, "w", encoding="utf-8"), indent=2, ensure_ascii=False)
    bin_ = os.path.join(home, "bin")
    os.makedirs(bin_)
    for exe in ("Reidcc.exe", "reid.exe"):
        shutil.copy(os.path.join(guihome.RELEASE, exe), bin_)
    env = dict(guihome.env_for(root), CODEX_HOME=CODEX_HOME)
    chat, term, sids = str(uuid.uuid4()), None, []
    try:
        def turn(profile, prompt, *extra):
            p = subprocess.run([os.path.join(bin_, "reid.exe"), "--stream", profile, "--chat", chat, *extra, prompt],
                               cwd=work, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace",
                               timeout=900, stdin=subprocess.DEVNULL)
            events = [json.loads(line) for line in p.stdout.splitlines() if line.startswith("{")]
            sids.extend(e["session_id"] for e in events if e["type"] == "started")
            return [e.get("text", "") for e in events if e["type"] == "text_delta"]

        said = "".join(turn(OC, "Remember the word %s. Reply with just: noted." % WORD))
        check("1 a headless OpenCode turn", said.strip() != "", said)
        turn(CX, "Reply with just: ok.", "--switch-from", OC)

        term = Term([os.path.join(bin_, "reid.exe"), "--chat", "--resume", chat], work, env, COLS, ROWS)
        term.settle(first=8)
        text = term.text()
        check("2 the replayed chat is on screen", "reopened" in text and WORD in text and "switch · opencode → codex" in text, text[-900:])
        check("2 both asks are there", text.count("Remember the word") + text.count("Reply with just: ok.") >= 2, text[-400:])

        for ch in "What word did I give you at the start? Answer with it only.":
            term.send(ch)          # one key at a time, the way typing arrives
            time.sleep(0.02)
        term.send("\r")
        end = time.time() + 180
        while time.time() < end:
            text = term.text()
            tail = text[text.rfind("What word did I give you"):]
            if "esc stop" not in text and WORD in tail and "▍" not in tail:
                break
            time.sleep(0.3)
        tail = term.text()[term.text().rfind("What word did I give you"):]
        check("3 a follow-up in the reopened view answers with the word", WORD in tail, tail[-400:])
        check("3 the turn ends", "esc stop" not in term.text(), term.text()[-300:])

        term.send("\x08")  # ctrl+h / backspace on an empty composer: history
        term.settle()
        text = term.text()
        if "filter" not in text:
            print("---- screen after ctrl+h ----\n" + text)
        check("4 ctrl+h lists the chat with its turns and engines", "history" in text and "Remember the word" in text and "filter" in text, text[-900:])
        term.send(WORD[:4])
        term.settle()
        check("4 typing filters the list", WORD[:4] in term.text() and "filter" in term.text(), term.text()[-300:])
        term.send("\x1b")
        term.settle()
        check("4 esc closes the picker back to the chat", "filter" not in term.text(), term.text()[-300:])

        term.send("\x1b")  # leave the TUI
        rc = term.wait_exit(20)
        check("5 esc leaves the TUI cleanly", rc == 0, rc)

        meta = json.load(open(os.path.join(home, "chats", chat + ".json"), encoding="utf-8"))
        check("5 the sidecar kept the chat through the reopen, and counted the follow-up",
              meta.get("title", "").startswith("Remember the word") and meta.get("turns") == 3
              and meta.get("engines") == ["opencode", "codex"] and all(meta["sids"].get(p) for p in (OC, CX)), meta)

        # ---- Stage 3: tool folds, the history aliases, and Ctrl+C --------------------------------
        fixture = str(uuid.uuid4())
        now = time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime())
        records = [
            {"role": "user", "profile": OC, "engine": "opencode", "model": "", "text": "run three commands"},
            {"role": "assistant", "profile": OC, "engine": "opencode", "model": "", "parts": [
                {"tool": "shell", "summary": "echo ONE", "output": "ONE"},
                {"tool": "shell", "summary": "echo TWO", "output": "TWO"},
                {"tool": "shell", "summary": "echo THREE", "output": "THREE"},
                {"text": "done."}]},
        ]
        with open(os.path.join(home, "chats", fixture + ".jsonl"), "w", encoding="utf-8") as f:
            for record in records:
                f.write(json.dumps(record) + "\n")
        json.dump({"id": fixture, "created": now, "updated": now, "folder": work, "profile": OC,
                   "title": "run three commands", "turns": 1, "engines": ["opencode"], "sids": {}},
                  open(os.path.join(home, "chats", fixture + ".json"), "w", encoding="utf-8"))

        term = Term([os.path.join(bin_, "reid.exe"), "--chat", "--resume", fixture], work, env, COLS, ROWS)
        term.settle(first=8)
        text = term.text()
        check("6 three tool calls in a row fold into one line", "ran 3 commands" in text and "echo ONE" not in text, text[-900:])
        term.send("\r")  # empty composer: show the rows and their output's end
        term.settle()
        text = term.text()
        check("6 ↵ shows them, with the output the transcript kept", "echo ONE" in text and "ONE" in text and "THREE" in text, text[-900:])
        term.send("\r")
        term.settle()
        check("6 ↵ again folds them", "ran 3 commands" in term.text(), term.text()[-400:])

        term.send("draft")
        term.send("\x10")  # ctrl+p, with a draft in the box
        term.settle()
        check("7 ctrl+p opens history with a draft in the composer", "history" in term.text() and "filter" in term.text(), term.text()[-500:])
        term.send("\x1b")
        term.settle()
        for _ in range(5):
            term.send("\x7f")  # clear the draft
        term.send("/history\r")
        term.settle()
        check("7 /history opens it too, and clears the box", "filter" in term.text() and "run three commands" in term.text(), term.text()[-500:])
        term.send("\x1b")
        term.settle()
        term.send("\x1b")  # and again, out of the chat view
        rc = term.wait_exit(20)
        check("7 esc leaves the TUI cleanly", rc == 0, rc)

        # ---- Ctrl+C twice, in a console of its own (pywin32; the TUI's own console) ----------------
        out = os.path.join(root, "ctrl_c.txt")
        helper = shutil.which("python") or sys._base_executable
        if os.path.exists(helper):
            subprocess.run([helper, os.path.join(HERE, "ctrl_c_probe.py"), os.path.join(bin_, "reid.exe"), fixture, out],
                           env=env, timeout=90, capture_output=True)
        code = open(out).read().strip() if os.path.exists(out) else "not run"
        check("8 ctrl+c twice leaves the TUI at once", code == "0", code)
    finally:
        if term:
            term.kill()
        time.sleep(0.5)
        opencode = shutil.which("opencode")
        for sid in sids:
            if opencode and sid.startswith("ses_"):
                subprocess.run([opencode, "session", "delete", sid, "--standalone"], capture_output=True, timeout=60)
            elif sid:
                for f in glob.glob(os.path.join(CODEX_HOME, "sessions", "*", "*", "*", "*%s.jsonl" % sid)):
                    try:
                        os.remove(f)
                    except OSError:
                        pass
        guihome.remove_home(root)
    after = {f: os.path.getmtime(os.path.join(guihome.REIDCC, f)) for f in ("reid.json", "reid_state.json")}
    check("real reid.json / reid_state.json untouched", real == after)
    print("\n%d/%d passed" % (sum(results), len(results)))
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
