"""Chat history replay (vision\\Spec\\SPEC-0.2.7.md, Stage 2): the window's sidebar reopens past chats.

  1  open chat, a turn on OpenCode, switch to Codex, and back: one chat, three turns, two dividers
  2  its sidecar has the title, the folder, three turns, both engines and both session ids
  3  close the window, open a new chat: the history lists the first one (title, turns, engines)
  4  open it: the three asks, the replies and both switch dividers come back; sids come back
  5  a follow-up answers with turn 1's codeword (the session resumed, not a fresh one)
  6  switch to Codex: the carried switch still works after a reopen (the answer has the codeword)
  7  delete: keep first, then delete; the row goes and the files with it

OpenCode and Codex only, so it runs while Claude has no plan. Codex needs ~/.codex (a real sign-in);
Reidcc runs on a temp home, and the chats, OpenCode sessions and Codex threads it makes are deleted.

    python rs\\tests\\chat_history_flow.py
"""
import glob
import json
import os
import shutil
import subprocess
import sys
import time
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import guihome          # noqa: E402
import session_flow as sf   # noqa: E402
from chat_flow import Chat, check, ours, results  # noqa: E402

CODEX_HOME = os.environ.get("CODEX_HOME") or os.path.expanduser("~/.codex")
OC, CX = "h2oc", "h2cx"
WORD = "STAGE2-GUI"


def chat_page(win_id, timeout=20):
    end = time.time() + timeout
    while time.time() < end:
        pages = [p for p in json.load(urllib.request.urlopen("http://127.0.0.1:%d/json" % sf.PORT, timeout=2))
                 if p.get("type") == "page" and ("chat.html?id=%d" % win_id) in p.get("url", "")]
        if pages:
            return pages[0]
        time.sleep(0.2)
    raise RuntimeError("no chat page %d" % win_id)


def main():
    if not os.path.exists(os.path.join(CODEX_HOME, "auth.json")):
        print("skip  no Codex sign-in in %s" % CODEX_HOME)
        return 0
    real = {f: os.path.getmtime(os.path.join(guihome.REIDCC, f)) for f in ("reid.json", "reid_state.json")}
    root, home = guihome.make_home()
    work = os.path.join(root, "work")
    cfgp = os.path.join(home, "reid.json")
    cfg = json.load(open(cfgp, encoding="utf-8"))
    cfg.pop("open_in", None)  # session windows
    cfg["profiles"][OC] = {"engine": "opencode"}
    cfg["profiles"][CX] = {"engine": "codex"}
    json.dump(cfg, open(cfgp, "w", encoding="utf-8"), indent=2, ensure_ascii=False)
    bin_ = os.path.join(home, "bin")
    os.makedirs(bin_)
    for exe in ("Reidcc.exe", "reid.exe"):
        shutil.copy(os.path.join(guihome.RELEASE, exe), bin_)
    t, seen, made = None, set(), []
    try:
        t = guihome.Tauri(root, port=sf.PORT, exe=os.path.join(bin_, "Reidcc.exe"), extra_env={"CODEX_HOME": CODEX_HOME})
        time.sleep(1.0)
        t.js("__reid.selectRow(%d)" % t.js("__reid.state().names").index(OC))
        time.sleep(0.3)
        t.js("__reid.button('open chat')")
        chat = Chat(chat_page(1))
        chat_id = chat.st()["chat"]

        chat.turn("Remember the word %s. Reply with just: noted." % WORD)
        chat.js("__chat.pick(%s)" % json.dumps(CX))
        check("1 the button becomes a switch after the first turn", chat.st()["primary"] == "switch → codex", chat.st()["primary"])
        chat.turn("Reply with just: ok.")
        chat.js("__chat.pick(%s)" % json.dumps(OC))
        said = chat.turn("What word did I give you at the start? Answer with it only.").get("text", "")
        check("1 three turns, OpenCode → Codex → OpenCode, the third knows the word", WORD in said, said[:200])
        check("1 the sidebar has three asks and two dividers",
              chat.js("[document.querySelectorAll('.ask').length, document.querySelectorAll('.switch').length]") == [3, 2])

        sidecar = os.path.join(home, "chats", chat_id + ".json")
        meta = json.load(open(sidecar, encoding="utf-8")) if os.path.exists(sidecar) else {}
        check("2 the sidecar names the chat, folder, turns and engines",
              meta.get("title", "").startswith("Remember the word") and os.path.normcase(meta.get("folder", "")) == os.path.normcase(work)
              and meta.get("turns") == 3 and meta.get("engines") == ["opencode", "codex"], meta)
        check("2 both sessions are on disk", all(meta.get("sids", {}).get(p) for p in (OC, CX)), meta.get("sids"))
        made = [s for s in meta.get("sids", {}).values() if s]

        # a new window: no turns, then the first chat from the history sidebar
        t.js("__reid.button('open chat')")
        chat2 = Chat(chat_page(2))
        check("3 a new chat starts empty and gets its own id", chat2.st()["turns"] == 0 and chat2.st()["chat"] != chat_id, chat2.st())
        rows = chat2.js("__chat.history()")
        check("3 the history lists the first chat with its turns and engines",
              any("Remember the word" in r and "3 · opencode · codex" in r for r in rows), rows)

        chat2.js("__chat.open(%s)" % json.dumps(chat_id))
        time.sleep(0.5)
        st = chat2.st()
        check("4 the window is that chat again, its turns and sessions back",
              st["chat"] == chat_id and st["turns"] == 3 and st["sids"].get(OC) and st["sids"].get(CX), st)
        check("4 the asks and both dividers came back",
              chat2.js("[document.querySelectorAll('.ask').length, document.querySelectorAll('.switch').length]") == [3, 2])

        # a reload (review #8): the chat id lives in the URL now, so the window comes back to the same chat
        chat2.js("location.reload()")
        end = time.time() + 20
        reloaded = {}
        while time.time() < end:
            try:
                reloaded = chat2.st()
                if reloaded.get("chat") == chat_id:
                    break
            except Exception:
                pass
            time.sleep(0.3)
        check("4b a reload keeps the same chat and its turns", reloaded.get("chat") == chat_id and reloaded.get("turns") == 3, reloaded)

        said = chat2.turn("What word did I give you at the start? Answer with it only.").get("text", "")
        check("5 a follow-up resumes the replayed session", WORD in said, said[:200])
        chat2.js("__chat.pick(%s)" % json.dumps(CX))
        said = chat2.turn("Say the word I gave you at the start, nothing else.").get("text", "")
        check("6 the switch after a reopen still carries the chat", WORD in said, said[:200])

        # delete: keep leaves it, delete takes the row and both files
        chat2.js("__chat.click('#history .row .del')")
        chat2.js("__chat.click('#history .row .mini')")  # keep
        check("7 keep leaves the chat listed", any("Remember the word" in r for r in chat2.js("__chat.history()")))
        chat2.js("__chat.click('#history .row .del')")
        chat2.js("__chat.click('#history .row .mini.danger')")
        time.sleep(0.6)
        check("7 delete removes the row and the files",
              not any(chat_id in r for r in chat2.js("__chat.history()"))
              and not os.path.exists(sidecar) and not os.path.exists(os.path.join(home, "chats", chat_id + ".jsonl")))
    finally:
        for p in ours(bin_):
            try:
                p.kill()
            except Exception:
                pass
        if t:
            t.close()
        time.sleep(0.5)
        # the engine sessions this run made: OpenCode's own, and Codex threads in the real CODEX_HOME
        opencode = shutil.which("opencode")
        for sid in made:
            if opencode and sid.startswith("ses_"):
                subprocess.run([opencode, "session", "delete", sid, "--standalone"], capture_output=True, timeout=60)
            elif sid and not sid.startswith("ses_"):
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
