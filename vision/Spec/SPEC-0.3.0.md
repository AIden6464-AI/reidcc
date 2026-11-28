# SPEC: 0.3.0 — the end of vision v1, and the launcher's own form

Status: **proposed** 2026-11-28, after 0.2.6 beta (`v0.2.6`). Nothing here is built.
`SPEC-0.2.6` closed the engines thread (Claude Code, Codex, OpenCode, one carried conversation); this
closes what vision v1 still owes, plus the launcher work Reid himself deferred out of 0.2.5.

## Reid's words

> "this is main      first image        sec is medium           small is        and pod is   (witch should be a
> toggle not a size thange)" (Reid, 2026-11-22)

> "you can size it down into add headless mode, where the headless mode shows the process, how long it's
> taking" (Reid, 2026-11-19, vision v1 §4)

> "in there you could install plugins like in the settings and auto detect if it's codex or Claude  also on
> or off where Claude and codex doesn't even know that's it's off or there" (Reid, 2026-11-22)

> "Explicitly out of scope for 0.2.5 beta (defer to 0.3): Do not refactor the launcher forms, replace native
> <select> dropdowns, move delete, remove the launcher banner art, or add chatbot-style suggested prompts to
> the empty state." (the 0.2.5 polish brief, 2026-11-26)

## The idea in one line

0.3.0 finishes vision v1 — headless run strips, the pod as a toggle, a key for medium, the rigs pieces that
are still to do — and then gives the launcher the form refactor 0.2.5 deferred, ending with plugins you can
install and switch off.

## Scope

| # | What | Where it is now | Spec |
|---|---|---|---|
| 1 | **The pod is a toggle**, from any size and back to the size it was; a key for **medium**; dragging under 340 × 240 stops folding into the pod | `Alt+3`/drag still folds; no key for medium; pod not a toggle | `SPEC-vision-v1.md` §1 |
| 2 | **Headless run strip**: shrink a session window (or a pane) and the terminal gives way to `codex · main ● running · 01:42 · "Editing src/auth.rs"`, with `waiting for you` in oxide; growing brings the live terminal back at the same scroll | not built (the last unbuilt piece of vision v1) | `SPEC-vision-v1.md` §4 |
| 3 | **Rigs finish**: headless panes inside a rig, a key per rig, rigs in the TUI (they already open from medium) | beta built 2026-11-23; these three missing | `SPEC-vision-v1.md` §5 |
| 4 | **Launcher form refactor** (his 0.2.5 deferral list): the form arrangement, native selects replaced by Reidcc's own, delete moved to its final place, the banner art, suggested prompts in the empty state | deferred from 0.2.5 | this spec, below |
| 5 | **Plugins you install and switch off** in settings: install from a marketplace name, git URL or folder; Reidcc tells whether it's a Claude Code or Codex plugin and puts it where that engine looks; **off** takes it out of the engine's sight completely (store it under local data, remove its entries), on puts it back; per profile too | settings lists plugins, read-only; the list also fails since a Claude Code update | `SPEC-plugins.md` |

## 4. The launcher form, decided

Reid likes the old launcher's form factor and wants it merged into 2.0 ("can we meger the uis for the 2.0
because i like the form facter"). `SPEC-form.md` built the tall, narrow arrangement in 0.2.2; 0.3.0 is the
cleanup pass over it, not a new layout:

- one column at medium, the profile list beside the fields at main (already true);
- **native `<select>`s retire**: the profile, model, sign-in and proxy pickers become Reidcc's own lists
  (the 1 px `line2` box, `✓`/`·` marks, keyboard first) — same behaviour, same wording;
- **delete moves** into the profile menu row it belongs in (`new profile · duplicate · delete · make default`
  in one row, inline confirm stays);
- **the banner art** returns to the launcher's empty state (it left the screen in the 2.0 restyle);
- **suggested prompts** in the chat's empty state, in Reidcc's voice (no chatbot phrasing).

## Build order

1. **Sizes:** pod toggle, medium key, no drag-fold. Small, and it finishes vision v1 §1.
2. **Headless:** run strip for a window, then a pane. Rigs get headless panes and a per-rig key right after
   (they share the run strip's state line).
3. **Form:** the four items in §4, in that order, each its own commit.
4. **Plugins:** install and on/off per `SPEC-plugins.md`, then per profile.

## Done when

- Every vision v1 section is either built or explicitly dropped by Reid; nothing says "not built yet"
  except the command center.
- `sizes_flow` covers the pod toggle and medium's key; a new `headless_flow` covers the strip in a window
  and a pane; `dock_flow` covers headless panes in a rig and a rig's key.
- Plugins: install one, both engines' formats; switch it off and the engine's own list, config and runtime
  know nothing of it; switch it on and it is back exactly as it was.
- `cargo test --workspace` and the existing flows stay green.

## Not in 0.3.0

- **Reid command center** (a separate app on top, `SPEC-agent-cli.md`), and anything that drives one engine
  from another.
- OpenCode through the proxy; moving thinking or reasoning between engines.
- Replaying older turns when a chat window is reopened (Milestone 2.1 — parked, not dropped).
- The dev release channel in settings (needs a dev channel to exist).

## Your call

1. Order: headless before the form, or the form first? (This spec puts headless first because it is the last
   vision v1 piece.)
2. Keys: `Alt+1` main, `Alt+2` medium, `Alt+3` small, and the pod on its own key (`Alt+P`?) — or keep
   `Alt+2` small and give medium another key?
3. Suggested prompts: still wanted, or drop them from the list?
4. Does the pod also get a button in the launcher, or only a key?
