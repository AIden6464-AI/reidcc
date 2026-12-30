//! What the screens say about a profile: its one-line summary and its launch check.

use crate::engines::{self, codex};
use crate::{on, profiles, proxy, py, text, Ctx, Obj};
use serde_json::Value;

/// Short persona name for tags (file name without extension), or "".
pub fn persona_name(prof: &Obj) -> String {
    py::splitext(&py::basename(&text(prof, "persona"))).0
}

fn stem(path: &str) -> String {
    py::splitext(&py::basename(path)).0
}


/// One profile as reid.json keeps it. The raw object is the storage: typed reads and writes go through
/// it, so keys this version doesn't know (a newer Reidcc, or a hand edit) survive every save. Validation
/// is `check`, below.
#[derive(Clone, Debug)]
pub struct Profile {
    pub name: String,
    raw: Obj,
}

impl Profile {
    pub fn new(name: &str, value: &Value) -> Result<Profile, String> {
        match value {
            Value::Object(raw) => Ok(Profile { name: name.to_string(), raw: raw.clone() }),
            other => Err(format!("Profile {name} has to be an object, not {}.", crate::json::compact(other))),
        }
    }

    /// The profile `name` in `cfg`, or a typed error (a missing one, or not an object).
    pub fn get(cfg: &Obj, name: &str) -> Result<Profile, String> {
        match profiles(cfg).get(name) {
            Some(value) => Profile::new(name, value),
            None => Err(format!("There's no profile {name}.")),
        }
    }

    fn empty(name: &str) -> Profile {
        Profile { name: name.to_string(), raw: Obj::new() }
    }

    pub fn raw(&self) -> &Obj {
        &self.raw
    }

    pub fn into_value(self) -> Value {
        Value::Object(self.raw)
    }

    pub fn engine(&self) -> &'static str {
        engines::engine_name(&self.raw)
    }

    pub fn model(&self) -> String {
        text(&self.raw, "model")
    }

    pub fn text(&self, key: &str) -> String {
        text(&self.raw, key)
    }

    pub fn on(&self, key: &str) -> Option<&Value> {
        on(&self.raw, key)
    }

    pub fn has(&self, key: &str) -> bool {
        self.raw.contains_key(key)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.raw.insert(key.to_string(), value);
    }

    pub fn remove(&mut self, key: &str) {
        self.raw.shift_remove(key);
    }

    pub fn persona_name(&self) -> String {
        persona_name(&self.raw)
    }
}

pub fn summary(ctx: &Ctx, cfg: &Obj, name: &str) -> String {
    let profile = Profile::get(cfg, name).unwrap_or_else(|_| Profile::empty(name));
    let p = profile.raw();
    let engine = profile.engine();
    let cx = engine != "claude";
    let mut bits: Vec<String> = if cx { vec![engine.into()] } else { vec![] };
    let model = text(p, "model");
    bits.push(if !model.is_empty() { model } else if cx { "engine default".into() } else { "provider default".into() });
    let settings = text(p, "settings");
    if !settings.is_empty() {
        let miss = if py::exists(&ctx.resolve(&settings)) { "" } else { " (missing)" };
        bits.push(format!("{}{}{miss}", if cx { "" } else { "api " }, stem(&settings)));
    } else {
        bits.push(signin_default(ctx, engine));
    }
    let persona = text(p, "persona");
    if !persona.is_empty() {
        let miss = if py::exists(&ctx.resolve(&persona)) { "" } else { " (missing)" };
        let rep = if text(p, "mode") == "replace" { " (replace)" } else { "" };
        bits.push(format!("persona {}{rep}{miss}", persona_name(p)));
    }
    if on(p, "memory").is_some() {
        bits.push("memory".into());
    }
    let px = proxy::list(p);
    if !px.is_empty() {
        bits.push(format!("proxy {}", px.join("+")));
    }
    if p.contains_key("tools") {
        let n = crate::list(p, "tools").len();
        bits.push(if n > 0 { format!("{n} tools") } else { "no tools".into() });
    }
    let mcp = text(p, "mcp");
    if !mcp.is_empty() {
        bits.push(if mcp == "none" { "no mcp".into() } else { format!("mcp {}", stem(&mcp)) });
    }
    for (k, words) in [("no_chrome", "chrome off"), ("no_connectors", "connectors off"), ("safe", "safe mode")] {
        if on(p, k).is_some() {
            bits.push(words.into());
        }
    }
    let claude_only = engines::claude_only_on(p);
    if cx && !claude_only.is_empty() {
        bits.push(format!("won't start: {} {} Claude only", claude_only.join(", "), if claude_only.len() > 1 { "are" } else { "is" }));
    }
    bits.join(" · ")
}

/// What a profile with no sign-in file uses: Claude's subscription, `codex login`, OpenCode's own setup.
pub fn signin_default(ctx: &Ctx, engine: &str) -> String {
    match engine {
        "codex" => codex::login_label(ctx),
        "opencode" => "opencode setup".into(),
        _ => "subscription".into(),
    }
}

/// The sign-in files an engine can use: codex\*.toml for Codex, opencode\*.json for OpenCode,
/// json\*.json for Claude, stored the way reid.json keeps them (relative to the Reidcc folder), sorted.
pub fn signin_files(ctx: &Ctx, engine: &str) -> Vec<String> {
    let files: Vec<String> = match engine {
        "codex" => py::glob(&ctx.codex_dir, "*.toml"),
        "opencode" => py::glob(&ctx.opencode_dir, "*.json"),
        _ => py::glob(&py::join(&ctx.home, &["json"]), "*.json").into_iter().filter(|f| !f.contains("token_log")).collect(),
    };
    let mut out: Vec<String> = files.iter().map(|f| ctx.relpath(f)).collect();
    out.sort();
    out
}

/// Footer words when `check` failed because that engine isn't on PATH.
pub fn missing_engine_status(error: &str) -> Option<String> {
    if error.contains("Can't find Claude Code") {
        Some("Claude Code not installed".into())
    } else if error.contains("Can't find Codex") {
        Some("Codex not installed".into())
    } else if error.contains("Can't find OpenCode") {
        Some("OpenCode not installed".into())
    } else {
        None
    }
}

/// Can this profile start here? (error, command preview, what's on: persona/memory). Shared by
/// the launcher and the TUI so both show the same `ready · persona + memory` and preview.
pub fn check(ctx: &Ctx, cfg: &Obj, name: &str, cwd: &str) -> (Option<String>, String, Vec<&'static str>) {
    let profile = Profile::get(cfg, name).unwrap_or_else(|_| Profile::empty(name));
    let p = profile.raw();
    let have: Vec<&str> = [("persona", "persona"), ("memory", "memory")].iter()
        .filter(|(k, _)| on(p, k).is_some()).map(|(_, w)| *w).collect();
    let launch = match engines::build(ctx, cfg, name, &[], Some(cwd), false) {
        Ok(l) => l,
        Err(e) => return (Some(e.0), String::new(), have),
    };
    launch.remove_temps();
    let engine = engines::engine_of(p, name).unwrap_or("claude");
    let home = format!("{}/", ctx.home.replace('\\', "/").trim_end_matches('/'));
    let ui = codex::ui_settings();
    let mut shown: Vec<String> = vec![];
    for a in &launch.argv[1..] {
        // Reidcc's own status line and title: like Claude's statusline, not shown
        if ui.contains(a) && shown.last().map(String::as_str) == Some("-c") {
            shown.pop();
            continue;
        }
        shown.push(a.clone());
    }
    let mut cmd = vec![engine.to_string()];
    cmd.extend(shown.iter().map(|a| if a.contains("reid_") { "<temp>".into() } else { a.replace(&home, "") }));
    let mut preview = py::list2cmdline(&cmd);
    if proxy::plan(ctx, p).ok().flatten().is_some() {
        preview = format!("via proxy {} · {preview}", proxy::list(p).join("+"));
    }
    (None, preview, have)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_keeps_the_keys_it_does_not_know() {
        let raw = serde_json::json!({"engine": "codex", "model": "gpt-5.5", "future": {"keep": true}, "hand_edited": 1});
        let mut profile = Profile::new("main", &raw).unwrap();
        assert_eq!(profile.engine(), "codex");
        profile.set("model", serde_json::json!("gpt-6"));
        profile.remove("engine");
        let out = profile.into_value();
        assert_eq!(out["future"], serde_json::json!({"keep": true}), "an unknown key survives a change");
        assert_eq!(out["hand_edited"], 1, "and a hand-edited one too");
        assert_eq!(out["model"], "gpt-6");
        assert!(out.get("engine").is_none(), "only what was removed goes");
    }

    #[test]
    fn a_profile_that_is_not_an_object_is_named_not_loaded() {
        let bad = Profile::new("main", &serde_json::json!(3)).unwrap_err();
        assert!(bad.contains("main") && bad.contains("object"), "{bad}");
    }

    #[test]
    fn a_missing_engine_is_named_in_the_status() {
        assert_eq!(missing_engine_status("Can't find Claude Code. If it's updating, this clears in a moment; otherwise install it.").as_deref(),
                   Some("Claude Code not installed"));
        assert_eq!(missing_engine_status("Can't find Codex. Install it (npm install -g @openai/codex), then try again.").as_deref(),
                   Some("Codex not installed"));
        assert_eq!(missing_engine_status("Can't find OpenCode. Install it (npm install -g @opencode/cli), then try again.").as_deref(),
                   Some("OpenCode not installed"));
        assert_eq!(missing_engine_status("Can't find that folder. It may have moved."), None);
    }
}
