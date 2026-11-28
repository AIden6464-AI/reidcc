<span class="tag">the launcher</span>

# Chat

**open chat**, beside resume, opens a chat window on the launcher's folder and profile: one composer over
Claude Code and Codex. Each turn runs the real engine headless (`reid --stream`) and streams its text and
tool lines as they come.

## A turn

- **send** runs the turn; **stop** ends it.
- Turns read `edits` or `read-only`. Before you send, the composer says what the next turn may do:
  `edits · no shell` for Claude Code, `edits · shell` for Codex. Read-only uses each engine's own flags;
  for Claude Code it also takes away every MCP tool.
- 3 or more tool lines in a row fold into one: `ran N commands ›`.
- Context and cost show only when the engine reports them: Claude Code reports both. Codex reports token counts instead: the thread's total so far, `19.9k in · 5 out` after each turn and in · cached · out in the side panel; its context and cost stay hidden, never 0.
- After a turn that edits files, a **changed** block lists them (from git). Each file opens to its diff.
  New files over 2 MB aren't listed.

## Switch engines

Pick another profile and **send** becomes `switch → <engine>`. Reidcc writes `.reid/handoff.md` in the
folder (changed files, diff stat) and passes it to the next engine.

The conversation goes along too. The chat's transcript becomes a new session of the next engine, so it
answers from everything you and the other engines said. Each reply in it says which engine said it
(`[codex · gpt-5.5]`), and tool calls come along as text lines (`[ran in codex] shell: npm test`) with the
end of their output, so a failed test run's error goes along too. The chat
shows `context carried: 5 turns in a new claude session`.

- A chat longer than 60% of the next engine's window carries the first turn and the newest ones that fit,
  with one line where the gap is.
- If the engine won't take the session, or won't resume it, the conversation goes in front of your message
  as text, and the chat says `context passed as text`. The turn still runs, once.
- The transcript stays in Reidcc's `chats\` folder, one file per chat. It keeps each tool line and the last
  2 KB of its output.

## Open terminal

**open terminal** continues the chat's session in a session window, with the full engine.

## One at a time

A session window and a chat can share a folder. A turn that may edit files needs the folder to itself:
when something else holds it, the composer says so and offers `focus window` or `send read-only`.

## Tune

**tune** sets effort, and turns single MCP servers and plugins off or on.

- **Beside the model in the launcher:** for the profile. Saved in `reid.json` as `effort`, `mcp_off` and `plugins`.
- **In a chat:** for that chat's turns only. `reid.json` stays as it is. The model can change here too.

In a chat you can also type it, in the window or the terminal:

| Type | Does |
|---|---|
| `/model sonnet` | the next turns run sonnet |
| `/effort high` | the next turns run at high effort |
| `/effort default` | back to the profile's own |
| `/model` or `/effort` | opens tune |

## History

The window keeps every chat. Its **history** sidebar lists this folder's past chats; pick one and its turns,
tool lines and `switch →` dividers come back, with the engine sessions it used. The chat's id is in the
window's URL, so a reload brings the same chat back. `×` deletes a chat, with `keep` beside it; a chat whose
profile was deleted still replays, and another profile can carry on from it.

In a terminal: `reid chats` lists them; `reid --chat --resume <id|last>` opens one. Inside the chat,
`ctrl+h` (on an empty composer), `ctrl+p` or `/history` opens the picker: type to filter, `↵` opens, `esc`
closes.

## In a terminal

`c` in the TUI, or `reid --chat [profile]`, opens the same chat in text.

| Key | Does |
|---|---|
| `tab` | pick the profile |
| `ctrl+r` | read-only |
| `ctrl+t` | open terminal |
| `ctrl+d` | the diff |
| `ctrl+e` | tune |
| `ctrl+h` / `ctrl+p` / `/history` | past chats |
| `↵` (empty composer) | show folded tool calls and their output |
| `home` | jump to the top |
