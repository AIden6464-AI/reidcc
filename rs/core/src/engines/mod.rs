//! The engine boundary: one module per coding tool, each turning a profile into the command,
//! environment and temp files that start it (SPEC-rust-rewrite: "build(profile) -> argv, env,
//! temp files").

pub mod claude;
pub mod codex;
pub mod opencode;
pub mod tuning;

use crate::stream::{Event, Turn};
use crate::{err, profiles, py, Ctx, Env, Obj, R, BASE_MODELS};
use serde_json::Value;

pub const ENGINES: [&str; 3] = ["claude", "codex", "opencode"];

/// One engine's line-shaped output, as `Event`s: each engine's module reads its own JSON, and the
/// stream only relativizes what comes back and hands it to the caller.
pub trait LineParser {
    fn line(&mut self, json: &Value) -> Vec<Event>;
}

/// What every engine offers the rest of Reidcc, so the code asks the engine instead of matching its
/// name: launch it, say whether a session is still there, build a `--stream` turn's argv, pick up a
/// session window's resume, read a line, and list its models. The statusline has no shared branch:
/// each engine's `build` already sets its own (SPEC-0.2.7 Stage 4).
pub trait Engine: Sync {
    fn name(&self) -> &'static str;
    /// the tool's name in sentences ("replace Codex's prompt")
    fn tool(&self) -> &'static str;
    #[allow(clippy::too_many_arguments)] // the profile, its name, the context, the rest: all needed
    fn build(&self, ctx: &Ctx, cfg: &Obj, name: &str, prof: &Obj, extra: &[String], cwd: Option<&str>, prepare: bool) -> R<Launch>;
    fn exists(&self, env: &Env, cwd: &str, id: &str) -> bool;
    fn stream_args(&self, prof: &Obj, turn: &Turn, own: &[String], launch: &mut Launch, resume: Option<&str>) -> Option<String>;
    /// A session window's resume: argv, and the session id when it's known before the engine starts.
    fn session_resume(&self, prof: &Obj, extra: &[String], launch: &mut Launch, cwd: &str, resume: Option<&str>) -> (Option<String>, String);
    fn parser(&self) -> Box<dyn LineParser>;
    /// Models to offer on top of the profiles' own (Claude's names, `opencode models`); empty for Codex.
    fn models(&self) -> Vec<String>;
    /// A profile arg that sets the engine's own permission guards (or turns them off).
    fn own_guard(&self, arg: &str) -> bool;
    /// The line a session window's bar ends with (`/reid`, `/quit`).
    fn back(&self) -> &'static str;
    /// Only Claude has the `/reid` command and its return flag.
    fn reid_flag(&self) -> bool {
        false
    }
}

/// The engine for a name that `engine_of` accepted.
pub fn of(name: &str) -> &'static dyn Engine {
    match name {
        "codex" => &codex::ENGINE,
        "opencode" => &opencode::ENGINE,
        _ => &claude::ENGINE,
    }
}

/// Fields only Claude Code understands, with the words the screens use.
pub const CLAUDE_ONLY: [(&str, &str); 6] = [("tools", "a tools limit"), ("mcp", "an MCP choice"),
    ("safe", "safe mode"), ("no_chrome", "chrome off"), ("no_connectors", "connectors off"),
    ("settings_json", "settings_json")];

pub struct Launch {
    pub argv: Vec<String>,
    pub env: Env,
    pub temps: Vec<String>,
}

impl Launch {
    pub fn remove_temps(&self) {
        for t in &self.temps {
            let _ = std::fs::remove_file(t);
        }
    }
}

/// Exactly "claude", "codex" or "opencode"; missing (or null) means claude. Anything else is an error.
pub fn engine_of(prof: &Obj, name: &str) -> R<&'static str> {
    match prof.get("engine") {
        None | Some(Value::Null) => Ok("claude"),
        Some(Value::String(s)) if s == "claude" => Ok("claude"),
        Some(Value::String(s)) if s == "codex" => Ok("codex"),
        Some(Value::String(s)) if s == "opencode" => Ok("opencode"),
        Some(v) => err(format!("Profile {name}: there's no engine called {}. Use claude, codex or opencode.", crate::json::text(v))),
    }
}

/// For the screens: never fails.
pub fn is_codex(prof: &Obj) -> bool {
    prof.get("engine").and_then(Value::as_str) == Some("codex")
}

/// The profile's engine for the screens: never fails (an unknown one shows as claude, and its launch says why).
pub fn engine_name(prof: &Obj) -> &'static str {
    engine_of(prof, "").unwrap_or("claude")
}

/// The coding tool's name in sentences ("replace Codex's prompt").
pub fn tool_name(engine: &str) -> &'static str {
    of(engine).tool()
}

/// The Claude-only fields switched on in this profile, in screen words. "tools" counts whenever
/// present: even [] means "no tools", a limit.
pub fn claude_only_on(prof: &Obj) -> Vec<&'static str> {
    CLAUDE_ONLY.iter().filter(|(k, _)| prof.get(*k).is_some_and(|v| *k == "tools" || crate::json::truthy(v)))
        .map(|(_, w)| *w).collect()
}

/// Codex and OpenCode refuse a profile with Claude-only fields on, naming them.
pub(crate) fn refuse_claude_only(prof: &Obj, name: &str, engine: &str) -> R<()> {
    let on_c = claude_only_on(prof);
    let Some((last, rest)) = on_c.split_last() else { return Ok(()) };
    let listing = if rest.is_empty() { last.to_string() } else { format!("{} and {last}", rest.join(", ")) };
    err(format!("{engine} can't use {listing}. Turn {} off for {name}, or pick a Claude profile.",
                if rest.is_empty() { "it" } else { "them" }))
}

pub fn is_claude_model(model: &str) -> bool {
    !model.is_empty() && (BASE_MODELS.contains(&model) || model.to_lowercase().starts_with("claude"))
}

/// Return the launch for profile `name`. Everything that can fail is checked before any temp
/// file is written. `prepare=false` (previews) only matters for Codex and OpenCode: no prompt file written.
pub fn build(ctx: &Ctx, cfg: &Obj, name: &str, extra: &[String], cwd: Option<&str>, prepare: bool) -> R<Launch> {
    let profs = profiles(cfg);
    let Some(Value::Object(prof)) = profs.get(name) else {
        if profs.contains_key(name) {
            return err(format!("Profile {name} isn't an object. Fix it in reid.json."));
        }
        return err(format!("No profile named {name}. Profiles: {}.", profs.keys().cloned().collect::<Vec<_>>().join(", ")));
    };
    of(engine_of(prof, name)?).build(ctx, cfg, name, prof, extra, cwd, prepare)
}

/// A profile's file field: resolved, and it has to exist.
pub(crate) fn need(ctx: &Ctx, name: &str, path: &str, what: &str) -> R<String> {
    let full = ctx.resolve(path);
    if !py::exists(&full) {
        return err(format!("Can't find the {what} for {name}: {}. Pick it again in settings.", crate::show_path(&full)));
    }
    Ok(full)
}

/// env[k] = str(v) for the profile's env field; null removes the variable.
pub(crate) fn apply_env(env: &mut Env, prof: &Obj) {
    if let Some(Value::Object(m)) = prof.get("env") {
        for (k, v) in m {
            if v.is_null() {
                env.shift_remove(k);
            } else {
                env.insert(k.clone(), crate::json::text(v));
            }
        }
    }
}

pub(crate) fn io(e: std::io::Error) -> crate::ReidError {
    crate::ReidError(e.to_string())
}
