// The chat window (vision\Spec\SPEC-unified-interface.md Part 6): one folder, one composer over Claude
// Code and Codex. Each turn is `reid --stream` (rs\app\src\chat.rs); its events land here as they come.
import { invoke, Channel } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { md } from "./md";

type Info = { folder: string; shown: string; profile: string; profiles: [string, string][] };
type Ev = { type: string; [k: string]: unknown };
type Out = { kind: "event"; event: Ev } | { kind: "exit"; rc: number; stopped: boolean; err: string };
type FileStat = { path: string; added: number | null; removed: number | null };
type Changed = { from: string; to: string; files: FileStat[] };
/** a profile's own tuning (from reid.json) or this chat's changes over it: `reid --stream --with` */
type Tune = { model?: string; effort?: string; mcp_off?: string[]; plugins?: Record<string, boolean> };
type Tuning = { own: Tune; models: string[]; efforts: string[]; mcp: string[]; plugins: { id: string; on: boolean }[] };
/** a chat's sidecar, as the history sidebar lists it */
type Row = { id: string; title: string; folder: string; updated: string; turns: number; engines: string[]; profile: string; sids: Record<string, string> };
type Replay = { chat: string; meta: Row; records: Ev[] };

const params = new URLSearchParams(location.search);
const id = Number(params.get("id"));
const win = getCurrentWindow();
const $ = <T extends HTMLElement = HTMLElement>(s: string) => document.getElementById(s) as T;
function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
}

const col = $("col"), stream = $("stream"), field = $<HTMLTextAreaElement>("field"), pick = $<HTMLSelectElement>("pick");
const go = $<HTMLButtonElement>("go"), ro = $("ro"), note = $("note");

let info: Info = { folder: "", shown: "", profile: "", profiles: [] };
const engines: Record<string, string> = {};
/** the profile the conversation is with; the picker can point elsewhere (then send is a switch) */
let cur = "";
/** each profile's session in this window: the next turn with it continues that one */
const sids: Record<string, string> = {};
/** this window's chat transcript (reid --stream --chat): a switch carries it into the next engine. A
 *  reload keeps it, and the history sidebar can open another one, by its id in the URL. */
let chatId = params.get("chat") || crypto.randomUUID();
function inUrl(): void {
  try { history.replaceState(null, "", `?id=${id}&chat=${chatId}`); } catch { /* about:blank in a test */ }
}
let turns = 0, readOnly = false, running = false, began = 0, tick = 0;
let context: number | null | undefined, cost = 0;
/** the thread's token counts so far, when the engine reports them (Codex does; null otherwise, never zeros) */
type Tokens = { in: number; cached: number | null; out: number };
let tokens: Tokens | null = null;
/** the held session the note is waiting on, and its poll */
let waitSid = "", poll = 0;
const engine = (p: string) => engines[p] ?? "claude";

// ---------------------------------------------------------------- the bar ---
const pad = (n: number) => String(n).padStart(2, "0");
// context only when the engine reported it: Codex doesn't, and "context unknown" in three places said nothing
const ctxText = (pct: number) => `context ${Math.round(pct)}%`;
/** 5, 19.9k, 120k: the voice guide's short counts */
const short = (n: number) => n < 1000 ? String(n) : n < 99_950 ? `${(n / 1000).toFixed(1)}k` : `${Math.round(n / 1000)}k`;
const tokText = (tk: Tokens) => `${short(tk.in)} in · ${short(tk.out)} out`;
const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
function bar(): void {
  const where = $("where");
  where.title = info.shown;
  where.replaceChildren(el("b", "", folderName(info.shown)), document.createTextNode(`  ${cur} · ${engine(cur)}${readOnly ? " · read-only" : ""}`));
  const parts: Node[] = [];
  if (running) {
    const s = Math.floor((Date.now() - began) / 1000);
    parts.push(el("span", "live", `● ${pad(Math.floor(s / 60))}:${pad(s % 60)}`));
  } else {
    parts.push(document.createTextNode("ready"));
  }
  if (context != null) parts.push(document.createTextNode(" · "), el("span", context >= 90 ? "hot" : context >= 75 ? "warn" : "", ctxText(context)));
  $("meters").replaceChildren(...parts);
}
$("min").onclick = () => win.minimize();
$("max").onclick = () => win.toggleMaximize();
$("close").onclick = () => win.close();

// ------------------------------------------------------------- the stream ---
const atBottom = () => stream.scrollHeight - stream.scrollTop - stream.clientHeight < 40;
function keep(f: () => void): void {
  const stick = atBottom();
  f();
  if (stick) stream.scrollTop = stream.scrollHeight;
}

/** the turn being drawn */
let t: { reply: HTMLElement; tools: HTMLElement; text: HTMLElement | null; raw: string; caret: HTMLElement; sawText: boolean; ro: boolean; undo: () => void } | null = null;

function ask(profile: string, q: string, undo: () => void): void {
  col.querySelector(".empty")?.remove();
  const a = el("div", "ask");
  a.append(el("span", "who", `${profile} · ${engine(profile)} ›`), el("span", "q", q));
  const reply = el("div", "reply");
  const tools = el("div", "tools");
  const caret = el("span", "caret");
  reply.append(tools, caret);
  col.append(a, reply);
  stream.scrollTop = stream.scrollHeight; // sending brings you to your message, even after scrolling up
  t = { reply, tools, text: null, raw: "", caret, sawText: false, ro: readOnly, undo };
}

function onEvent(e: Ev, profile: string): void {
  if (!t) return;
  const tt = t;
  keep(() => {
    switch (e.type) {
      case "started":
        sids[profile] = String(e.session_id);
        field.value = "";
        sideSessions();
        break;
      case "text_delta":
        if (!tt.text) {
          tt.text = el("div", "text");
          tt.raw = "";
          tt.reply.insertBefore(tt.text, tt.caret);
        }
        tt.raw += String(e.text ?? "");
        tt.text.innerHTML = md(tt.raw); // the whole paragraph again: a fence or ** may close in this delta
        tt.sawText = true;
        break;
      case "tool_call": {
        // a tool after text starts a new paragraph below it
        if (tt.text) {
          tt.tools = el("div", "tools");
          tt.reply.insertBefore(tt.tools, tt.caret);
          tt.text = null;
        }
        const line = el("div", "tool");
        line.append(el("b", "", String(e.name ?? "").toLowerCase()), el("span", "", String(e.summary ?? "")));
        addTool(tt.tools, line);
        break;
      }
      case "usage":
        context = e.context_pct as number | null;
        if (typeof e.cost_usd === "number") cost = e.cost_usd;
        tokens = (e.tokens as Tokens | null) ?? null;
        sideContext();
        bar();
        break;
      case "error":
        onError(e);
        break;
      case "note":
        tt.reply.insertBefore(el("div", "carried", String(e.text ?? "")), tt.caret);
        break;
    }
  });
}

/** this many tool lines in a row and more fold into one line that opens on a click */
const FOLD_AT = 3;
const SHELLS = ["shell", "bash", "powershell"];
function addTool(box: HTMLElement, line: HTMLElement): void {
  let list = box.querySelector<HTMLElement>(":scope > .tlist");
  if (!list && box.childElementCount + 1 < FOLD_AT) {
    box.append(line);
    return;
  }
  if (!list) {
    list = el("div", "tlist");
    list.append(...box.children);
    const head = el("button", "thead");
    head.onclick = () => openFold(box);
    box.replaceChildren(head, list);
  }
  list.append(line);
  foldLabel(box);
}
function openFold(box: HTMLElement): void {
  box.classList.toggle("open");
  foldLabel(box);
}
/** "ran 10 commands ›" when every line is a shell call, "10 tool calls ›" otherwise */
function foldLabel(box: HTMLElement): void {
  const names = [...box.querySelectorAll(".tool b")].map((b) => b.textContent ?? "");
  const what = names.every((n) => SHELLS.includes(n)) ? `ran ${names.length} commands` : `${names.length} tool calls`;
  box.querySelector(".thead")!.textContent = `${what} ${box.classList.contains("open") ? "⌄" : "›"}`;
}

/** reid's errors: a lock refusal becomes the composer's note; the rest go in the stream */
function onError(e: Ev): void {
  const msg = String(e.message ?? e.raw ?? "");
  if (e.kind === "refused") {
    if (/open in another window/.test(msg)) {
      const sid = sids[pickedProfile()] ?? "";
      showNote("in terminal", "This session is open in a terminal.", [["focus terminal", focusTerminal]]);
      if (sid) waitFree(sid);
    } else if (/window is open in this folder/.test(msg)) {
      showNote("locked", "A Reidcc window is open in this folder.", [["focus window", focusTerminal], ["send read-only", sendReadOnly]]);
    } else if (/turn is writing/i.test(msg)) {
      showNote("locked", "Another turn is writing in this folder.", [["send read-only", sendReadOnly]]);
    } else {
      showNote("refused", msg, []);
    }
    // nothing ran: the ask stays in the field, and a refused switch isn't one
    t?.reply.previousElementSibling?.remove();
    t?.reply.remove();
    t?.undo();
    t = null;
    bar();
    sideSessions();
    return;
  }
  if (t) t.reply.insertBefore(el("div", "fail", e.kind === "unknown" ? `${engine(cur)} ended (${e.exit_code}).${msg ? "\n" + msg : ""}` : msg), t.caret);
}

function showNote(lbl: string, text: string, acts: [string, () => void][]): void {
  const parts: HTMLElement[] = [el("span", "lbl", lbl), el("span", "", text)];
  for (const [label, f] of acts) {
    const b = el("button", "act", label);
    b.onclick = f;
    parts.push(b);
  }
  note.replaceChildren(...parts);
  note.hidden = false;
}
function clearNote(): void {
  note.hidden = true;
  note.replaceChildren();
  waitSid = "";
  clearInterval(poll);
}

/** the session is held by another window: the note stays until it lets go */
function waitFree(sid: string): void {
  clearInterval(poll);
  waitSid = sid;
  poll = window.setInterval(async () => {
    if (waitSid !== sid) return;
    if (!(await invoke("chat_holder", { sid }))) clearNote();
  }, 1500);
}

async function focusTerminal(): Promise<void> {
  await invoke("chat_focus", { id });
}
function sendReadOnly(): void {
  setReadOnly(true);
  clearNote();
  void send();
}

function meta(stopped: boolean, rc: number): void {
  if (!t) return;
  const s = Math.round((Date.now() - began) / 1000);
  const bits = stopped ? ["stopped"] : [`${pad(Math.floor(s / 60))}:${pad(s % 60)}`];
  if (!stopped && context != null) bits.push(ctxText(context));
  if (!stopped && cost > 0) bits.push(`$${cost.toFixed(cost < 1 ? 3 : 2)}`);
  if (!stopped && tokens) bits.push(tokText(tokens));
  if (!stopped) bits.push(t.ro ? "read-only" : "edits");
  if (!stopped && rc !== 0 && !t.reply.querySelector(".fail")) bits.push(`exit ${rc}`);
  t.reply.append(el("div", "meta", bits.join(" · ")));
}

/** +n bone, −n oxide; a zero is neither, so it's muted */
const count = (sign: string, n: number) => el("span", n === 0 ? "zero" : sign === "+" ? "plus" : "minus", `${sign}${n}`);

async function changedBlock(reply: HTMLElement): Promise<void> {
  const c = await invoke<Changed | null>("chat_changed", { id }).catch(() => null);
  if (!c || !c.files.length) return;
  const box = el("div", "changed shut");
  const add = c.files.reduce((n, f) => n + (f.added ?? 0), 0), del = c.files.reduce((n, f) => n + (f.removed ?? 0), 0);
  const head = el("button", "head");
  head.append(el("span", "", `changed · ${c.files.length} file${c.files.length === 1 ? "" : "s"}`),
              count("+", add), count("−", del), el("span", "tw", "▸"));
  head.onclick = () => {
    box.classList.toggle("shut");
    head.lastElementChild!.textContent = box.classList.contains("shut") ? "▸" : "▾";
  };
  box.append(head);
  for (const f of c.files) {
    const row = el("button", "file");
    const n = el("span", "n");
    n.append(f.added == null ? el("span", "zero", "bin") : count("+", f.added), document.createTextNode(" "),
             f.removed == null ? el("span") : count("−", f.removed));
    row.append(el("span", "", f.path), n);
    let d: HTMLElement | null = null;
    row.onclick = async () => {
      if (d) { d.remove(); d = null; return; }
      const text = await invoke<string>("chat_file_diff", { id, from: c.from, to: c.to, path: f.path }).catch(String);
      d = el("div", "diff");
      for (const line of text.split("\n")) {
        d.append(el("div", line.startsWith("@@") ? "h" : line.startsWith("+") ? "a" : line.startsWith("-") ? "d" : "", line || " "));
      }
      row.after(d);
    };
    box.append(row);
  }
  keep(() => reply.insertBefore(box, reply.querySelector(".meta")));
}

function openHandoff(): void {
  void invoke("chat_handoff", { id }).catch((e) => showNote("handoff", String(e), []));
}

function divider(from: string, to: string): HTMLElement {
  const d = el("div", "switch");
  const link = el("button", "link", ".reid/handoff.md");
  link.onclick = () => openHandoff();
  d.append(el("span", "", `switch · ${engine(from)} → ${engine(to)}`), el("span", "t3", "·"), link);
  keep(() => col.append(d));
  $("hsec").hidden = false;
  const h = el("button", "link", "open");
  h.onclick = () => openHandoff();
  const row = el("div", "kv");
  row.append(el("span", "", `${from} → ${to}`), el("span", "r t3"), h);
  $("handoff").replaceChildren(row);
  return d;
}

// ----------------------------------------------------------- the sidebar ---
function sideSessions(): void {
  const rows = info.profiles.filter(([p]) => sids[p] || p === cur).map(([p, e]) => {
    const r = el("div", p === cur ? "row sel" : "row");
    r.append(el("span", "", `${p} · ${e}`), el("span", "r", sids[p] ? sids[p].slice(0, 8) : "new"));
    return r;
  });
  $("sessions").replaceChildren(...rows);
}
function sideContext(): void {
  const kv = (k: string, v: string) => {
    const r = el("div", "kv");
    r.append(el("span", "", k), el("span", "r", v));
    return r;
  };
  const rows: HTMLElement[] = [];
  if (context != null) rows.push(kv("context", `${Math.round(context)}%`));
  if (cost > 0) rows.push(kv("cost", `$${cost.toFixed(3)}`));
  if (tokens) {
    rows.push(kv("tokens in", short(tokens.in)));
    if (tokens.cached != null) rows.push(kv("cached", short(tokens.cached)));
    rows.push(kv("tokens out", short(tokens.out)));
  }
  rows.push(kv("turns", String(turns)));
  $("context").replaceChildren(...rows);
}

// ------------------------------------------------------------- history ---
/** Past chats: the current folder's first, then the rest. Click one to replay it in this window. */
async function sideHistory(): Promise<void> {
  const box = $("history");
  const { chats } = await invoke<{ chats: Row[] }>("chat_history").catch(() => ({ chats: [] as Row[] }));
  if (!chats.length) {
    box.replaceChildren(el("div", "kv", "No past chats yet."));
    return;
  }
  const here = chats.filter((r) => r.folder === info.folder);
  const rest = chats.filter((r) => r.folder !== info.folder);
  box.replaceChildren(...[...here, ...rest].map(historyRow));
}

function historyRow(r: Row): HTMLElement {
  const row = el("div", r.id === chatId ? "row sel" : "row");
  row.tabIndex = 0;
  const detail = [String(r.turns), ...(r.engines ?? [])].join(" · ");
  row.append(el("span", "h", r.title || "(no title)"), el("span", "r t3", detail));
  const del = el("button", "del", "×");
  del.title = "delete this chat";
  del.onclick = (ev) => { ev.stopPropagation(); confirmDelete(row, r); };
  row.append(del);
  row.onclick = () => { if (r.id !== chatId) void openChat(r.id); };
  return row;
}

/** delete is a second click, with keep beside it (the profile delete's pattern) */
function confirmDelete(row: HTMLElement, r: Row): void {
  const keep = el("button", "mini", "keep");
  keep.onclick = (ev) => { ev.stopPropagation(); void sideHistory(); };
  const yes = el("button", "mini danger", "delete");
  yes.onclick = async (ev) => {
    ev.stopPropagation();
    await invoke("chat_delete", { id, chat: r.id }).catch(() => {});
    if (r.id === chatId) newChat();
    void sideHistory();
  };
  row.replaceChildren(el("span", "h", `Delete "${r.title || r.id}"?`), keep, yes);
}

function newChat(): void {
  chatId = crypto.randomUUID();
  inUrl();
  for (const profile of Object.keys(sids)) delete sids[profile];
  turns = 0;
  col.replaceChildren();
  empty();
  sideSessions();
  sideHistory();
  sideContext();
  primary();
  bar();
  field.focus();
}

function empty(): void {
  col.replaceChildren(el("div", "empty", `${info.shown} · ask ${cur} anything. Turns make edits, or only read with read-only on; open terminal for shell and tests.`));
}

function historyDivider(from: string, to: string): HTMLElement {
  const d = el("div", "switch");
  d.append(el("span", "", `switch · ${engine(from)} → ${engine(to)}`), el("span", "t3", "·"), el("span", "t3", "from history"));
  return d;
}

async function openChat(chat: string): Promise<void> {
  try {
    replay(await invoke<Replay>("chat_replay", { id, chat }));
  } catch (e) {
    showNote("history", `Couldn't open that chat: ${String(e)}`, []);
  }
}

/** Fill the stream from a chat's transcript; its sidecar brings the engine sessions back. */
function replay(r: Replay): void {
  chatId = r.chat;
  inUrl();
  for (const profile of Object.keys(sids)) delete sids[profile];
  Object.entries(r.meta.sids ?? {}).forEach(([profile, sid]) => { if (sid) sids[profile] = String(sid); });
  turns = 0;
  clearNote();
  col.replaceChildren();
  let last = "";
  for (const rec of r.records) {
    if (rec.role === "user") {
      turns++;
      const a = el("div", "ask");
      a.append(el("span", "who", `${rec.profile} · ${rec.engine} ›`), el("span", "q", String(rec.text ?? "")));
      col.append(a);
    } else if (rec.role === "assistant") {
      const name = String(rec.engine ?? "");
      if (last && last !== name) col.append(historyDivider(last, name));
      last = name;
      const reply = el("div", "reply");
      const tools = el("div", "tools");
      for (const part of (rec.parts ?? []) as { text?: string; tool?: string; summary?: string }[]) {
        if (part.text && part.text.trim()) {
          const text = el("div", "text");
          text.innerHTML = md(part.text.trim());
          reply.append(text);
        } else if (part.tool) {
          const line = el("div", "tool");
          line.append(el("b", "", part.tool.toLowerCase()), el("span", "", part.summary ?? ""));
          addTool(tools, line);
        }
      }
      if (tools.childElementCount) reply.append(tools);
      col.append(reply);
    }
  }
  const lastProfile = String(r.meta.profile ?? "");
  if (lastProfile && engines[lastProfile]) {
    cur = lastProfile;
    pick.value = cur;
  } else if (lastProfile) {
    showNote(`profile ${lastProfile} deleted`, "Pick a profile to continue; the switch carries this chat.", []);
  }
  sideSessions();
  sideContext();
  primary();
  bar();
  stream.scrollTop = stream.scrollHeight;
}

// ------------------------------------------------------------ tuning (2C) ---
/** what this chat changed per profile; the panel's choices per profile */
const tunes: Record<string, Tune> = {}, tunings: Record<string, Tuning> = {};
const tunebox = $("tunebox"), tmodel = $<HTMLSelectElement>("tmodel"), teffort = $<HTMLSelectElement>("teffort");
const tuneOf = (p: string): Tune => (tunes[p] ??= {});
function tuneSummary(p: string): string {
  const t = tunes[p] ?? {};
  const parts = [t.model, t.effort].filter((v): v is string => !!v);
  if (t.mcp_off || t.plugins) parts.push("tools changed");
  return parts.join(" · ");
}
function tuneButton(): void {
  const s = tuneSummary(pickedProfile());
  $("tune").querySelector(".m")!.textContent = s ? `· ${s}` : "";
}
function fill(sel: HTMLSelectElement, values: string[], own: string | undefined, now: string | undefined): void {
  sel.replaceChildren();
  const first = el("option", "", own ? `${own} (the profile's)` : "default");
  first.value = "";
  sel.append(first);
  for (const v of values.filter((v) => v !== own)) {
    const o = el("option", "", v);
    o.value = v;
    sel.append(o);
  }
  sel.value = now && now !== own ? now : "";
}
function checks(box: HTMLElement, items: { name: string; on: boolean }[], flip: (name: string, on: boolean) => void): void {
  // SPEC-one-look 1.4: on/off is ✓ / · (the read-only toggle's marks), never a browser checkbox
  box.replaceChildren(...items.map(({ name, on }) => {
    const b = el("button", "toggle"), mark = el("span", "m");
    const paint = () => { mark.textContent = on ? "✓" : "·"; b.setAttribute("aria-checked", String(on)); };
    b.setAttribute("role", "checkbox");
    b.title = name;
    b.append(mark, ` ${name}`);
    b.onclick = () => { on = !on; paint(); flip(name, on); tuneButton(); };
    paint();
    return b;
  }));
  if (!items.length) box.replaceChildren(el("span", "none", "none found"));
}
async function drawTune(): Promise<void> {
  const p = pickedProfile();
  const tn = (tunings[p] ??= await invoke<Tuning>("chat_tuning", { id, profile: p }));
  if (p !== pickedProfile()) return; // picked another meanwhile
  const t = tuneOf(p);
  fill(tmodel, tn.models, tn.own.model, t.model);
  fill(teffort, tn.efforts, tn.own.effort, t.effort);
  const off = () => t.mcp_off ?? tn.own.mcp_off ?? [];
  checks($("tmcp"), tn.mcp.map((name) => ({ name, on: !off().includes(name) })), (name, on) => {
    t.mcp_off = on ? off().filter((n) => n !== name) : [...off().filter((n) => n !== name), name];
  });
  checks($("tplugins"), tn.plugins.map(({ id: name, on }) => ({ name, on: t.plugins?.[name] ?? on })), (name, on) => {
    t.plugins = { ...(tn.own.plugins ?? {}), ...(t.plugins ?? {}), [name]: on };
  });
}
function pickValue(sel: HTMLSelectElement, key: "model" | "effort"): void {
  const t = tuneOf(pickedProfile());
  if (sel.value) t[key] = sel.value; else delete t[key];
  tuneButton();
}
/** /model sonnet, /effort high, /effort default: the tune panel's choice typed in the box; alone, it opens the panel */
async function slashTune(key: "model" | "effort", value: string | undefined): Promise<void> {
  const p = pickedProfile();
  if (!value) {
    field.value = "";
    tunebox.hidden = false;
    primary();
    return void drawTune();
  }
  const tn = (tunings[p] ??= await invoke<Tuning>("chat_tuning", { id, profile: p }));
  clearNote();
  if (key === "effort" && value !== "default" && !tn.efforts.includes(value)) {
    return showNote("tune", `effort is one of ${["default", ...tn.efforts].join(" · ")}`, []);
  }
  const t = tuneOf(p), own = tn.own[key];
  if (value === "default" || value === own) delete t[key]; else t[key] = value;
  field.value = "";
  primary();
  if (!tunebox.hidden) void drawTune();
  showNote("tune", `${p} · ${key} ${t[key] ?? (own ? `${own} (the profile's)` : "default")} · from the next turn, this chat only`, []);
}
tmodel.onchange = () => pickValue(tmodel, "model");
teffort.onchange = () => pickValue(teffort, "effort");
$("tune").onclick = () => {
  tunebox.hidden = !tunebox.hidden;
  if (!tunebox.hidden) void drawTune();
};

// ----------------------------------------------------------- the composer ---
const pickedProfile = () => pick.value || cur;
const switching = () => pickedProfile() !== cur && turns > 0;
function setReadOnly(on: boolean): void {
  readOnly = on;
  ro.querySelector(".m")!.textContent = on ? "✓" : "·";
  capability();
  bar();
}
/** what the next turn may do: Claude turns lose Bash and PowerShell, Codex keeps its sandboxed shell */
function capability(): void {
  const shell = engine(pickedProfile()) === "codex" ? "shell" : "no shell";
  $("cap").textContent = `${readOnly ? "read-only" : "edits"} · ${shell}`;
}
function primary(): void {
  if (running) {
    go.textContent = "stop";
    go.className = "btn stop";
    go.disabled = false;
  } else {
    go.textContent = switching() ? `switch → ${engine(pickedProfile())}` : "send";
    go.className = "btn primary";
    go.disabled = !field.value.trim();
  }
  pick.disabled = running;
  field.placeholder = `Ask ${pickedProfile()}…`;
  tuneButton();
  capability();
}

async function send(): Promise<void> {
  const prompt = field.value.trim();
  if (running || !prompt) return;
  const slash = /^\/(model|effort)(?:\s+(\S+))?$/.exec(prompt);
  if (slash) return slashTune(slash[1] as "model" | "effort", slash[2]);
  const profile = pickedProfile();
  const from = switching() ? cur : null;
  clearNote();
  running = true;
  began = Date.now();
  context = undefined;
  cost = 0;
  tokens = null;
  // a refused switch undoes itself: no divider, the sidebar's handoff as it was
  const prev = cur, side = [$("hsec").hidden, [...$("handoff").childNodes]] as const;
  const div = from ? divider(from, profile) : null;
  cur = profile;
  ask(profile, prompt, () => { cur = prev; div?.remove(); $("hsec").hidden = side[0]; $("handoff").replaceChildren(...side[1]); });
  const turnRo = readOnly;
  primary();
  bar();
  tick = window.setInterval(bar, 1000);
  const chan = new Channel<Out>();
  chan.onmessage = (m) => {
    if (m.kind === "event") return onEvent(m.event, profile);
    void finish(m, turnRo);
  };
  try {
    const changes = tunes[profile] && Object.keys(tunes[profile]).length ? tunes[profile] : null;
    await invoke("chat_send", { id, profile, prompt, readOnly: turnRo, resume: sids[profile] ?? null, switchFrom: from, with: changes, chat: chatId, chan });
  } catch (e) {
    void finish({ kind: "exit", rc: 1, stopped: false, err: String(e) }, turnRo);
  }
}

async function finish(m: Extract<Out, { kind: "exit" }>, turnRo: boolean): Promise<void> {
  clearInterval(tick);
  const reply = t?.reply;
  if (t) {
    t.caret.remove();
    // reid itself failed (bad args, a crash): nothing streamed, so its stderr says why
    if (m.err && !m.stopped && !t.sawText && !t.reply.querySelector(".fail")) t.reply.insertBefore(el("div", "fail", m.err), t.tools.nextSibling);
    meta(m.stopped, m.rc);
    turns++;
  }
  t = null;
  if (reply && !turnRo) await changedBlock(reply); // still running till then: the turn ends with its diff
  running = false;
  sideSessions();
  sideContext();
  sideHistory();
  primary();
  bar();
  field.focus();
}

go.onclick = () => (running ? void invoke("chat_stop", { id }) : void send());
ro.onclick = () => setReadOnly(!readOnly);
pick.onchange = () => {
  primary();
  if (!tunebox.hidden) void drawTune();
};
field.oninput = () => primary();
field.onkeydown = (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    void send();
  }
};
$("term").onclick = () => invoke("chat_terminal", { id, profile: pickedProfile(), sid: sids[pickedProfile()] ?? null });

// ------------------------------------------------------------------ start ---
(async () => {
  info = await invoke<Info>("chat_info", { id });
  for (const [p, e] of info.profiles) {
    engines[p] = e;
    const o = el("option", "", `${p} · ${e}`);
    o.value = p;
    pick.append(o);
  }
  cur = info.profile;
  pick.value = cur;
  document.title = `chat · ${info.shown}`;
  inUrl();
  const asked = params.get("chat");
  const opened = asked ? await invoke<Replay>("chat_replay", { id, chat: asked }).catch(() => null) : null;
  if (opened) replay(opened);
  else empty();
  sideHistory();
  sideSessions();
  sideContext();
  primary();
  bar();
  field.focus();
})();

// rs\tests\chat_flow.py drives and reads the window through this
(window as unknown as { __chat: object }).__chat = {
  state: () => ({ cur, sids: { ...sids }, turns, running, readOnly, context, chat: chatId, note: note.hidden ? "" : note.textContent,
                  primary: go.textContent, picked: pickedProfile() }),
  type: (s: string) => { field.value = s; primary(); },
  pick: (p: string) => { pick.value = p; primary(); },
  readOnly: (on: boolean) => setReadOnly(on),
  tunes: () => JSON.parse(JSON.stringify(tunes)),
  click: (sel: string) => (document.querySelector(sel) as HTMLElement | null)?.click(),
  open: (chat: string) => openChat(chat),
  history: () => [...document.querySelectorAll("#history .row")].map((row) => (row as HTMLElement).textContent ?? ""),
  md,
};
