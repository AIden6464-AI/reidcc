# SPEC: 0.2.7 (retire the Python reference, reopen chats, refine the TUI, settle the internals)

Status: released 2026-11-28 as 0.2.7 beta (tag `v0.2.7` on main `9f55a21`; built on dev through `553de94`,
stages 1–3 and 4.1–4.3i). Rev 1. Follows
0.2.6 beta (shipped 2026-11-28: dev `4354db4`,
main `6d40e47`, tag `v0.2.6`). Builds on `SPEC-unified-interface.md` (chat, `--stream`, the switch) and
`SPEC-0.2.6.md` (the transcript, `chats\`, the carried switch).

Reid's plan, 2026-11-28:
> "Stage 1 — Retire Python parity & slim the repo (unblocks TUI work)."
> "Stage 2 — Chat history replay (GUI + TUI)."
> "Stage 3 — TUI refinement (rs/cli/src/tui.rs + rs/cli/src/chat.rs)."
> "Stage 4 — Structural & parked audit cleanup (separate commits per CLAUDE.md)."

## The idea in one line

Reidcc stops carrying its own past. The Python app and the harnesses that pinned Rust to it go, so the TUI
can be made better than the GUI instead of identical to the old one. A chat's history becomes something you
can reopen, in the window and in the terminal, with its engine sessions intact. The three engines and the
profile get one shape underneath, and the audit list that has been parked since 0.2.1–0.2.6 is cleared.

**Why this order:** Stage 1 must go first because `tui_parity.py` freezes the TUI cell by cell against
`reid.py`; Stage 3 cannot move while that test exists. Stage 2 depends on nothing and is what Reid asked for
after using 0.2.6. Stage 4 is last so it never mixes with either feature, and its commits are separate per
CLAUDE.md ("cleanup passes go in their own commit").

---

## Part 0: what's there now (read 2026-11-28)

- **The Python app**: `python\reid.py` (96 KB, CLI + TUI) and `python\reid_gui.py` (59 KB, Tk window). Nobody
  runs it; the Rust app has shipped since 0.2.0.
- **The Python tools**: `python\build\` stays with the repo: `make_assets.py` (35 KB) still generates the gate
  and emblem frames, the TUI art, `reidcc.ico` and the site's WebP cuts, with `build.ps1`, `reidcc.spec` and
  `reidcc_icon.png` beside it. It is the only source of that art.
- **The parity harnesses**: `rs\tests\parity.py` (21 KB, `reid.json` edits), `gui_parity.py` (10 KB, Tk vs
  window shots), `tui_parity.py` (23 KB, pyte screen cells against `reid.py`). They are the reason every UI
  change also has to be argued against the Python original. `gui_parity.py` still reports 13 known diffs
  since `b84e642` (Rust drops `optimize` from a Codex profile's proxy; Python keeps it).
- **Tracked screenshots**: 61 PNGs under `rs\tests\gui_shots` (38), `session_shots` (8) and `dock_shots` (15).
  The GUI flows overwrite them on every run, so a run leaves the tree dirty or risks committing Reid's own
  captures.
- **Chats on disk**: `REIDCC_HOME\chats\<uuid>.jsonl` (0.2.6's `rs\core\src\transcript.rs`): a `user` record per
  ask, an `assistant` record per reply, each with `profile`, `engine`, `model` and its text/tool parts.
- **What a chat remembers**: the GUI keeps `chatId` and `sids[profile]` in the page (`rs\ui\src\chat.ts:34-36`);
  the TUI keeps the same in memory for the run. Nothing on disk names a chat or its per-engine session ids,
  so a reload or a new window starts a new transcript and a switch afterwards carries nothing
  (review finding #8).
- **The TUI**: `rs\cli\src\tui.rs` (57 KB) and `rs\cli\src\chat.rs` (47 KB), matched to `reid.py`'s cells by
  `tui_parity.py`.
- **Engine and profile code**: three `build` functions (`engines\claude.rs`, `codex.rs`, `opencode.rs`) with
  `engine == "…"` / `is_codex` branches spread through `stream.rs`, `session.rs`, `model.rs` and
  `tuning.rs`; `profile::check` previews by calling `engines::build(…, prepare=false)`.
- **Parked since the 2026-11-24 audit**: `taskkill` in three places, an 8-slot Restart Manager list that
  ignores `ERROR_MORE_DATA`, Codex's `thread_of` walking every day folder, OpenCode's title update before the
  turn reports, no `trim_memory` test, a duplicated `claude-stripped.cmd`, and clippy warnings.

---

## Stage 1: retire the Python reference (and slim the repo)

**Why:** parity was the right tool while Rust was a port. It is now the thing blocking the TUI (Stage 3) and
a second place to keep correct for nothing. Removing it also takes the largest stale part of the repo with it.

### 1.1 Delete the Python app, keep its tools

- Delete `python\reid.py`, `python\reid_gui.py` and `python\__pycache__\`.
- **Keep `python\build\` where it is** (Reid, 2026-11-28: "Keep all of the tools from python"):
  `make_assets.py` generates the frames for the gate and the emblem, the TUI art, `reidcc.ico` and the site's
  WebP cuts (SPEC-gate, SPEC-hand, SPEC-github-pages), and `build.ps1`, `reidcc.spec` and `reidcc_icon.png`
  stay beside it. Nothing moves to a new folder: the tools keep their home next to the history of who made
  the art. `build.ps1` / `reidcc.spec` only run if the Python app is ever rebuilt, which is why they stay with
  the tools rather than with the app.
- `guihome.make_home` stops copying anything from `python\` and drops `python_core()`; nothing else in
  `rs\tests` imports the Python app.

### 1.2 Delete the parity harnesses

- Delete `rs\tests\parity.py`, `rs\tests\gui_parity.py`, `rs\tests\tui_parity.py`, and `rs\tests\gui_shots.py`
  (it screenshots `reid_gui.py` beside `Reidcc.exe`; with the Python app gone there is nothing to put on the
  left).
- What stays and becomes the whole test story: `sizes_flow`, `settings_flow`, `session_flow`, `dock_flow`,
  `gui_flow`, `chat_flow`, `tui_chat_flow`, `switch_flow`, `opencode_flow`, `milestone1_flow`,
  `codex_resume_flow`, plus `cargo test --workspace`.
- Update the places that promise parity: `README.md` (the "153/154 byte-identical" and "175/175" lines),
  `CLAUDE.md` ("`py.rs` / `pyjson.rs` strictly for parity paths" — reworded in Stage 4, since the target is
  gone), and the spec references stay as history in `archive\`.

### 1.3 Stop tracking the test screenshots

- `git rm --cached -r rs\tests\gui_shots rs\tests\session_shots rs\tests\dock_shots`, then gitignore
  `rs\tests\*_shots\`.
- Keep the README and site screenshots: they live in `docs\` and `site\public\` and are separate.
- The flows still write the folders locally, so a person can look at the last run; a failed check names the
  shot it saved.

### 1.4 Archive the superseded specs

- Move to `vision\Spec\archive\` every spec whose work is built and whose behavior is in the code, or that a
  newer spec replaced. Keep the ones still steering (`SPEC-vision-v1`, the palette, design and voice docs,
  `SPEC-tui` until Stage 3, `SPEC-0.2.7` itself).
- The list, approved 2026-11-28 (Reid: "Approved—move the 14 superseded specs into vision/Spec/archive/
  and link them from vision/Spec/README.md"): `SPEC-rust-rewrite`, `SPEC-rust-tui-gui`,
  `SPEC-one-look`, `SPEC-one-window`, `SPEC-form`, `SPEC-hand`, `SPEC-gate`, `SPEC-proxy`,
  `SPEC-codex-signin-persona`, `SPEC-codex-opencode`, `SPEC-0.2.6`, `SPEC-user-trial` (+ results),
  `SPEC-website-0.2.5`, `SPEC-agent-cli` (replaced by `SPEC-unified-interface`).
- `vision\Spec\README.md` keeps one row per archived spec with a one-line "what it did", so the map survives
  the move.

**Done when:** `python\reid*.py` and the three harnesses are gone; `python\build\make_assets.py` still runs
and its outputs are unchanged; a full GUI run leaves `git status` clean; `cargo test --workspace` and the Rust
flows pass; the site builds.

---

## Stage 2: chat history replay (GUI + TUI)

**Why:** 0.2.6 keeps a transcript per chat but nothing can open one again, and a reload silently drops the
chat's identity and its engine session ids. The transcript is already the source of truth for a switch; it
should be the source of truth for reopening too.

### 2.1 A chat's identity on disk

- One sidecar per chat: `REIDCC_HOME\chats\<uuid>.json`:
  `{"id", "created", "updated", "folder", "profile", "title", "sids": {"<profile>": "<session id>"}}`.
  Written when a turn ends (with the transcript's last append), via the same temp-and-rename as
  `write_lines`. The transcript stays append-only and readable if the sidecar is missing.
- `title` is the first ask, cut like OpenCode's titles (60 characters, one line). `folder` is the real folder
  the chat ran in; a chat that spanned folders is out of scope (each window has one folder).
- Why a sidecar and not a record in the `.jsonl`: a damaged meta can't cost turns, and listing chats reads
  one small file per chat instead of parsing every transcript.

### 2.2 Listing chats

- `transcript::chats(ctx)` → `[{id, title, folder, updated, turns, engines}]`, newest first, from the sidecars
  (falling back to the transcript's mtime when there's no sidecar).
- `transcript::replay(ctx, id)` → the transcript as turns for the screen: ask, reply text, tool lines (name +
  summary, output optional), and the engine of each reply, so the UI can draw a `switch →` divider where the
  engine changes.
- `reid chats` lists them in the terminal; `reid --chat --resume <id|last>` opens one.

### 2.3 Retention and delete

- Chats are kept indefinitely; there is **no auto-purge** (Reid, 2026-11-28).
- **Manual delete** on a chat row, in the GUI and the TUI, with `keep` beside `delete` (the pattern the profile
  delete uses). It removes the sidecar and the transcript, and nothing else: no engine session is deleted, and
  a chat's native sessions keep their own lives in each engine's store.
- A chat whose folder is gone still lists and replays, read-only, and says so when sending.

### 2.4 GUI

- `chat_info` gains `chats` (the list for this folder first, then the rest) and the window's `chatId` comes
  from the request: `chat.html?id=<window>&chat=<chat id>`; a new chat gets a uuid and writes its sidecar on
  its first turn.
- **The picker is the chat window's right sidebar** (Reid, 2026-11-28: "In the chat window's right sidebar
  (past chats for the current folder), not on the launcher"): a `history` section above the chat's own
  `sids`/tune content, listing past chats for the current folder (rows: title, `n turns · engines`, time).
  Choosing one replays the transcript: user and assistant text as they were, tool lines folded as today, a
  `switch → <engine>` divider wherever the reply's engine changes, and the composer ready with `sids` restored
  from the meta. The launcher gets nothing new.

### 2.5 TUI

- The same list behind a key in `reid --chat` (proposal: `ctrl+h`), with type-to-filter, ↵ to open, `esc` back.
- `reid --chat --resume <id>` and `--resume last` open a chat directly, so a shell can reopen one.

### 2.6 Acceptance (`chat_replay_flow.py`, plus `tui_chat_flow.py`)

1. A disposable git repo; three turns: Claude (codeword), switch to Codex, switch to OpenCode.
2. Close the chat window. Reopen it from history (GUI: the picker through CDP; TUI: `ctrl+h` through winpty).
3. The three turns and both `switch →` dividers render in order; the sidecar's `sids` match the last
   `started` event of each engine.
4. Send a follow-up: it answers with the codeword from turn 1 (the session resumed, not a fresh one).
5. Switch to the third engine: it answers with the codeword again (the carried switch still works after a
   reopen).
6. Reload the page: `__chat.state().sids` comes back from the meta, and the window is still the same chat.
7. A chat whose sidecar is missing still lists and replays (from the transcript), without `sids`.
8. A chat whose folder is gone renders read-only and says so when sending.
9. Deleting a chat (with `keep` offered) removes its sidecar and transcript and nothing else; the list loses
   the row, and the engines' own sessions are untouched.
10. A chat whose profile was deleted still replays, with the quiet note
    `profile <name> deleted · pick a profile to continue`; picking another profile and sending continues
    (the switch carries the transcript, as any switch does).

### Stage 2 as built (2026-11-28)

- **The sidecar** is `chats\<uuid>.json` with `id`, `created`, `updated`, `folder`, `profile`, `title`,
  `turns`, `engines` and `sids`. `transcript::touch` writes it once per finished turn (after the reply record),
  atomically, and never re-reads the transcript except for a 0.2.6 chat that has none: then it reads once to
  keep the title, turn count and engines, and writes the sidecar. A stopped turn still has its ask, so it
  counts; a refused one has neither.
- **Core**: `transcript::meta`, `touch`, `chats` (newest first; a transcript with no sidecar lists from the
  records, without a folder), `delete` (sidecar and transcript; a missing one of the two is fine, both missing
  is an error), `Recorder::session` (the `Started` id). `opencode::title` is shared with the sidecar's title.
- **CLI**: `reid chats` (id, title, folder name, turns, engines); `reid --chat --resume <id|last>`.
- **GUI**: a `history` section at the top of the chat's right sidebar, the current folder's chats first; the
  chat id rides in the URL (`chat.html?id=N&chat=<id>`), so a reload replays the same chat (review #8);
  `chat_history`, `chat_replay` and `chat_delete` commands; delete offers `keep` first; the created session ids
  are restored to `sids`, and a deleted profile shows the quiet note and leaves any other profile pickable.
- **TUI**: the same list behind Ctrl+H. The console reports Ctrl+H and Backspace as the same byte (0x08), so it
  opens history only when the composer is empty and no turn is running; otherwise it still deletes. Type to
  filter, ↵ opens, esc closes. Replayed turns draw as asks, replies, tool rows and dividers; the switch divider
  from history doesn't claim `.reid/handoff.md` (that only follows a live switch).
- **Tests**: `chat_history_flow.py` 15/15 and `tui_history_flow.py` 11/11, both on OpenCode and Codex only
  (no Claude quota needed), plus unit tests for the sidecar, the list fallback, sorting, delete and the TUI
  filter. The live flows check the reopen, the reload, a follow-up on the resumed session, a switch after the
  reopen, and delete with `keep`.

---

## Stage 3: TUI refinement (after parity is retired)

**Why:** the TUI has been judged as a copy of `reid.py`. Reid wants it to be the nicer of the two (design doc,
2026-11-17: "i lowkey want the Reidcc tui to look and feel better then the gui"). With `tui_parity.py` gone, a
change here no longer needs a Python screen to match.

### 3.1 Chat history and browsing
- The picker from 2.5, plus the same list in the launcher's `chats` view; type-to-filter, newest first.
- Opening a chat shows where it came from: `folder · profile · engine` per turn, dividers for switches.

### 3.2 Tool lines
- One compact row per call (`shell: npm test`, `read: src/auth.rs`), expandable with ↵ to its output's end
  (the 2 KB tail the transcript keeps). Three or more consecutive calls fold into `ran N commands ›`, matching
  the GUI.

### 3.3 Scrolling and resize
- Page keys scroll the transcript without moving the composer; the view stays anchored when new text arrives
  unless it is already at the bottom.
- 80/120 columns and 24/40 rows: re-wrap, don't tear, keep the cursor row visible; no flicker (redraw whole
  frames, as the gate does).

### 3.4 Keys and exit
- One key per action, shown in the footer: `↵ send · ctrl+e tune · ctrl+t open terminal · ctrl+r read-only ·
  ctrl+h history · esc back`.
- Ctrl+C twice in quick succession exits the TUI and records the session's thread (today's behavior; it gets
  a scripted check).

### 3.5 Acceptance (`tui_chat_flow.py`)
- Reopen a replayed three-engine chat, filter the picker by a word, expand a tool row, resize 80×24 → 120×40 →
  80×24 with the same text, and exit with Ctrl+C twice inside 2 s, with the engine's session written down.

**Scope, signed off 2026-11-28:** history picker + replay in the TUI chat, cleaner tool display, smooth
scroll/resize, the Ctrl+C×2 fast-exit check, and light menu polish. **No full menu rewrite.** Not in Stage 3:
the banner art (built), the settings view in the TUI, mouse support.

### Stage 3 as built (2026-11-28)

- **Tool rows**: three or more in a row fold into `ran N commands` (or `N tool calls` when a row isn't a
  shell). ↵ on an **empty** composer opens them, and with them the end of each tool's output when the turn
  came from a transcript (replayed turns keep it; a live `--stream` turn doesn't, by design). ↵ again folds
  them. The composer's placeholder says `↵ shows tools` once a turn has any.
- **Opening history with a draft**: `/history` (and `/chats`) clear the box and open the picker; **Ctrl+P**
  opens it and leaves the draft in the box. Ctrl+H is unchanged (empty composer, no running turn).
- **Scroll**: `home` was added to `end`, `pgup`/`pgdn` and `up`/`down`; the view stays at the bottom while new
  text arrives unless it has been scrolled up, and every frame is laid out from the current width, so a resize
  re-wraps on the next frame.
- **Ctrl+C twice**: checked in a console of its own (`rs\tests\ctrl_c_probe.py` drives a real console with
  pywin32, because a ConPTY never delivers a console event); the TUI exits 0 within the 15 s wait. The
  behavior is the same as 0.2.6 (one press is enough; the check presses twice as a person would).
- **Not scripted**: the resize sequence. pywinpty's `setwinsize` did not reach the app's console size in this
  harness (the screen stayed at the old grid), so resize stays a manual check. The layout code itself has been
  width-driven since 0.2.0.
- **Tests**: `tui_history_flow.py` 18/18, on OpenCode and Codex only: replay, folds and their output, both
  history aliases, Ctrl+C, exit.

---

## Stage 4: structural and parked cleanup

Separate commits, one per numbered item below, per CLAUDE.md ("cleanup passes go in their own commit, never
mixed with feature work").

### 4.1 One engine shape
- A trait (or a struct with function pointers) covering what all three engines do: `build` (argv + env),
  `resume` (id exists, resume args), `stream` (parser + argv), `tune` (models, efforts, MCP, plugins),
  `statusline`. `claude.rs`, `codex.rs` and `opencode.rs` implement it; `stream.rs`, `session.rs`,
  `model.rs` and `tuning.rs` stop asking `engine == "…"` and `is_codex`.
- Why: every engine addition so far has meant editing five files and re-checking each `codex vs else claude`
  branch; OpenCode proved it again.

### 4.2 A typed profile
- `struct Profile` with the fields the screens use (name, engine, model, sign-in, persona, mode, memory,
  proxy, tools, mcp, the switches, extra args) and one validation path (`profile::check` returns typed
  errors, not strings).
- **`pyjson.rs` goes** (Reid, 2026-11-28): once `Profile` is typed, `serde_json` covers reading and a small
  writer covers `reid.json`'s formatting. `py.rs` is trimmed to the Windows helpers that are still genuinely
  needed — **keep `normcase` / `abspath`** for folder lock keys (`C:\Work`, `c:\work\` and `C:/Work` are one
  folder, and the test stays).
- Why: the Python-shaped helpers are the last part of the repo that exists for a program we are deleting.

### 4.3 The parked list

| Item | Where | What it is |
|---|---|---|
| Kill tree once | `core\session.rs:30`, `core\proxy.rs:188`, `app\session.rs:249,256` | three copies of `taskkill /F /T`; one `win::kill_tree(pid)` |
| Preview writes nothing | `engines\claude.rs` via `profile::check` → `build(prepare=false)` | a preview (launcher as you type, `reid --dry`) still writes the merged settings temp file and reads memory/prompt files; a preview should write nothing |
| Codex thread scan | `engines\codex.rs:385-407` (`thread_of`) | walks every `sessions\YYYY\MM\DD` folder; read today and yesterday only (keep the `since` filter) |
| OpenCode title later | `stream.rs:568` → `opencode::set_title` | runs before the turn reports; do it after, off the critical path |
| Restart Manager retry | `core\win.rs:160-177` (`file_holders`) | fixed 8 slots, `ERROR_MORE_DATA` ignored; ask for the returned count and retry once |
| Memory cap + test | `core\memory.rs` (`trim_memory`) | cap the journal, add the audit's test (long memory, non-ASCII, pinned facts kept) |
| One `claude-stripped` | `proxy\claude-stripped.cmd` vs `proxy\prompt-remover\claude-stripped.{cmd,sh}` | keep the one the add-ons call; delete the copy |
| Stray test processes | `rs\tests\guihome.py` (`Tauri`) | before a GUI run, kill `reid.exe`/`Reidcc.exe` started from `C:\Temp\reidgui_*` (a hung window holds the shared CDP port) |
| Clippy clean | `core\win.rs:259,267,274,275`; `core\engines\codex.rs:204,474,505`; `core\proxy.rs:11,19` | 4 `not_unsafe_ptr_arg_deref` errors, 3 `type_complexity`, 2 boolean simplifications; `cargo clippy --workspace --all-targets` green |


### Stage 4 as built (2026-11-28, in progress)

- **4.1 one Engine trait**: `engines::Engine` (build, exists, stream_args, session_resume, parser,
  models, own_guard, back), and `engines::of(name)` the one lookup. Each engine module holds its own
  `LineParser` and its argv/resume/guard code; `stream.rs`'s `Parser` only relativizes tool paths;
  `session.rs`, `tuning.rs` and the launch check stop matching names. Statusline had no shared branch:
  each build already writes its own. Tests: `cargo test --workspace`; `opencode_flow` 19/19;
  `chat_history_flow` 15/15; `codex_resume_flow` 13/14 (the miss is the Claude plan).
- **4.2 a typed Profile and serde_json**: `profile::Profile` owns the raw object, so unknown and
  hand-edited keys survive every save (two tests, plus a `save_json` round-trip test with a `future`
  key and a hand-edited flag). `pyjson.rs` is gone; `json.rs` wraps serde_json and keeps Python-style
  text/truthiness for the screens. reid.json keeps its layout and key order. **Still open**: the
  deeper `py.rs` trim (its Windows path helpers, `normcase`/`abspath`, stay).
- **4.3a one `kill_tree`**: core session, proxy stop and the window's session end call
  `win::kill_tree(pid)`; the callers keep their own waits.
- **4.3b a preview writes nothing**: Claude's build takes `prepare`; with false it pushes the
  `--settings`/`--system-prompt-file` flags with `reid_` placeholders instead of writing temp files. A
  test asserts an empty temp list for a preview and a real file for a launch.
- **4.3c `thread_of` reads today and yesterday** (local dates, civil-date helper tested at month and
  year ends). `shortcut:` a window left open for days is the case it misses.
- **4.3d a fire-and-forget title**: `opencode::set_title` spawns `opencode api session.update` detached
  (CREATE_NO_WINDOW, outside the engine's kill-on-close job, no wait), so GUI, TUI and `reid --stream`
  all stop paying the ~1 s in one place. `opencode_flow` waits for the title before checking it: 19/19.
- **4.3e Restart Manager grows**: `file_holders` asks for the needed slot count and retries on
  `ERROR_MORE_DATA` (three tries); a test opens a file here and gets this process back.
- **4.3f `trim_memory`**: the audit's test (long, non-ASCII memory; pinned facts and newest journal
  lines kept; within the limit plus the gap line).
- **4.3g one `claude-stripped`**: the root copy went; the prompt-remover's maintained launcher stays.
- **4.3h stray test processes**: `guihome.Tauri()` kills only `Reidcc.exe`/`reid.exe` whose path is
  under `C:\Temp\reidgui_*` before starting, so a dead run's hung window can't hold the CDP port.
- **4.3i clippy**: `cargo clippy --workspace --all-targets` prints nothing. The job helpers are unsafe
  fns with `# Safety` docs, `provider`/add-on rows have type aliases, boolean and let-else
  simplifications applied, and the hardcoded `0x0800_0000` became `windows_sys::CREATE_NO_WINDOW`.
- **Still open**: the deeper `py.rs` trim (4.2's second half), and the resize *script* from Stage 3
  (pywinpty's setwinsize doesn't reach the app here).

### 4.4 Done when
- `cargo test --workspace` and `cargo clippy --workspace --all-targets` both clean.
- All flows green, run one at a time.
- `reid --dry` creates no file in `%TEMP%` (a test before/after).
- Two sessions of one profile still write two proxy logs, and two windows in one folder still share it.

---

## Out of 0.2.7 (saved for 0.3.0)

- Launcher form unification.
- Profile search.
- A safer delete (undo or a confirm that isn't inline).
- The 0.3.0 milestone itself (unannounced).

---

## Build order

1. Stage 1 (1.1 → 1.3 → 1.4, then 1.2's test deletions once nothing imports them).
2. Stage 2 (2.1–2.3 core, then 2.4 GUI, then 2.5 TUI, then 2.6).
3. Stage 3.
4. Stage 4, one commit per item.

Each stage ends on `dev`, committed, not pushed; releases stay Reid's call.

---

## Decisions (signed off 2026-11-28)

1. **GUI history picker:** the chat window's right sidebar, at the top, listing past chats for the current
   folder. Nothing on the launcher. (2.4)
2. **Retention and delete:** keep chats indefinitely by default; manual delete per chat, with `keep` beside it;
   no auto-purge. (2.3)
3. **Stage 3 TUI scope:** history picker + replay in the TUI chat, cleaner tool display, smooth scroll/resize,
   the Ctrl+C×2 fast-exit check, and light menu polish — no full menu rewrite. (3.5)
4. **Archive list:** approved; the 14 specs move to `vision\Spec\archive\` and are linked from
   `vision\Spec\README.md`. (1.4)
5. **`py.rs` / `pyjson.rs`:** `pyjson.rs` is removed once `Profile` is typed (`serde_json` instead); `py.rs`
   keeps only the Windows helpers still needed, `normcase`/`abspath` included for the lock keys. (4.2)
6. **Deleted profile on reopen:** replay the history with the quiet note
   `profile <name> deleted · pick a profile to continue`, so another profile can take over. (2.6)
