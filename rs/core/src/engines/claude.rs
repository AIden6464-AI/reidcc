//! Claude Code: the command for a Claude profile.

use super::{apply_env, io, need, Launch, LineParser};
use crate::stream::{summary, text_of, tool_output, Event, EngineError, Turn, CLAUDE_WRITE_TOOLS};
use crate::{environ, err, list, memory, on, on_by_default, json, py, text, Ctx, Env, Obj, R};
use serde_json::Value;

/// Prefer the real claude.exe so args never pass through cmd.exe quoting.
pub fn find_claude() -> R<String> {
    let shim = py::which("claude");
    if let Some(s) = &shim {
        let exe = py::join(&py::dirname(s), &["node_modules", "@anthropic-ai", "claude-code", "bin", "claude.exe"]);
        if py::exists(&exe) {
            return Ok(exe);
        }
    }
    let native = py::expanduser("~/.local/bin/claude.exe");
    if py::exists(&native) {
        return Ok(native);
    }
    if let Some(s) = shim {
        return Ok(s);
    }
    // Also hit for a moment while Claude Code updates itself (its files are being replaced).
    err("Can't find Claude Code. If it's updating, this clears in a moment; otherwise install it.")
}

pub fn build(ctx: &Ctx, cfg: &Obj, name: &str, prof: &Obj, extra: &[String], cwd: Option<&str>, prepare: bool) -> R<Launch> {
    let settings_field = text(prof, "settings");
    if settings_field.to_lowercase().ends_with(".toml") {
        return err(format!("{settings_field} is a Codex sign-in file. Pick a Claude one, or use subscription."));
    }
    let mut argv = vec![find_claude()?];
    let mut env = environ();
    let mut temps = vec![];

    let mut settings = if settings_field.is_empty() { String::new() } else { need(ctx, name, &settings_field, "settings file")? };
    let ppath = match text(prof, "persona") {
        p if p.is_empty() => String::new(),
        p => need(ctx, name, &p, "persona file")?,
    };
    let mcp = text(prof, "mcp");
    let mcp_path = if !mcp.is_empty() && mcp != "none" { need(ctx, name, &mcp, "MCP config")? } else { String::new() };
    let mut extra_settings = match on(prof, "settings_json") {
        None => crate::Obj::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return err(format!("Profile {name}: settings_json has to be an object. Fix it in reid.json.")),
    };
    if let Some(Value::Object(switches)) = super::tuning::claude_plugins(prof) {
        let mut enabled = match extra_settings.get("enabledPlugins") { Some(Value::Object(m)) => m.clone(), _ => crate::Obj::new() };
        enabled.extend(switches);
        extra_settings.insert("enabledPlugins".into(), Value::Object(enabled));
    }
    crate::proxy::plan(ctx, prof)?; // validates the proxy field

    let model = text(prof, "model");
    if !model.is_empty() {
        argv.extend(["--model".into(), model]);
    }
    argv.extend(super::tuning::claude_args(prof));
    // Auth: a settings file means API mode (the file carries key + base URL).
    // No settings file means your Pro/Max login, so strip inherited API creds.
    if settings.is_empty() {
        for k in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL"] {
            env.shift_remove(k);
        }
    }
    let statusline = on_by_default(prof, "statusline"); // reid's telemetry line; "statusline": false opts out
    if !extra_settings.is_empty() || statusline {
        // Claude takes one --settings, so merge the profile's extras onto the file.
        let mut merged = Value::Object(crate::Obj::new());
        if !settings.is_empty() {
            let bad = |e: String| crate::ReidError(format!("{} isn't valid JSON ({e}). Fix it, then try again.", crate::show_path(&settings)));
            merged = json::load(&py::read_text(&settings, false).map_err(bad)?).map_err(bad)?;
        }
        let Value::Object(m) = &mut merged else {
            return err(format!("{} has to hold a JSON object. Fix it, then try again.", crate::show_path(&settings)));
        };
        for (k, v) in extra_settings {
            let joined = match (&v, m.get(&k)) {
                (Value::Object(new), Some(Value::Object(old))) => {
                    let mut o = old.clone();
                    o.extend(new.clone());
                    Value::Object(o)
                }
                _ => v,
            };
            m.insert(k, joined);
        }
        if statusline && !m.contains_key("statusLine") {
            m.insert("statusLine".into(), serde_json::json!({"type": "command", "command": ctx.statusline_command()}));
        }
        // the pid in the name tells sweep_temps the file belongs to a session that's still running;
        // a preview (prepare=false) shows the flag without writing the file (SPEC-0.2.7 4.3)
        settings = if prepare {
            let file = py::mkstemp(&format!("reid_settings_{}_", std::process::id()), ".json", &json::pretty(&merged)).map_err(io)?;
            temps.push(file.clone());
            file
        } else {
            format!("reid_settings_{}.json", std::process::id())
        };
    }
    if !settings.is_empty() {
        argv.extend(["--settings".into(), settings]);
    }

    let mut persona = if ppath.is_empty() { String::new() } else { py::read_text(&ppath, false).map_err(crate::ReidError)? };
    let replace = !persona.is_empty() && text(prof, "mode") == "replace";
    if replace {
        // Replacing Claude Code's prompt drops its environment section; put the basics back.
        persona = format!("{}\n\nWorking directory: {}. Platform: Windows; shells: PowerShell and Git Bash.\n",
                          py::rstrip(&persona), cwd.map(String::from).unwrap_or_else(py::getcwd));
    }
    let prompt = persona + &memory::memory_block(ctx, cfg, prof).map_err(io)?;
    if !py::strip(&prompt).is_empty() {
        let pfile = if prepare {
            let file = match py::mkstemp(&format!("reid_prompt_{}_", std::process::id()), ".md", &prompt) {
                Ok(p) => p,
                Err(e) => {
                    for t in &temps {
                        let _ = std::fs::remove_file(t);
                    }
                    return Err(io(e));
                }
            };
            temps.push(file.clone());
            file
        } else {
            format!("reid_prompt_{}.md", std::process::id())
        };
        argv.extend([if replace { "--system-prompt-file" } else { "--append-system-prompt-file" }.into(), pfile]);
    }

    if prof.contains_key("tools") {
        argv.extend(["--tools".into(), list(prof, "tools").join(",")]);
    }
    if !mcp_path.is_empty() {
        argv.extend(["--mcp-config".into(), mcp_path]);
    }
    if !mcp.is_empty() || on(prof, "safe").is_some() {
        argv.push("--strict-mcp-config".into());
    }
    if on(prof, "no_chrome").is_some() {
        argv.push("--no-chrome".into());
    }
    if on(prof, "no_connectors").is_some() {
        env.insert("ENABLE_CLAUDEAI_MCP_SERVERS".into(), "false".into());
    }
    if on(prof, "safe").is_some() {
        env.insert("CLAUDE_CODE_DISABLE_CLAUDE_MDS".into(), "1".into());
        if !settings_field.is_empty() {
            argv.push("--bare".into()); // --bare skips OAuth, so only valid in API mode
        }
    }
    apply_env(&mut env, prof);
    argv.extend(crate::args(prof));
    argv.extend(extra.iter().cloned());
    Ok(Launch { argv, env, temps })
}

// ---------------------------------------------------------------- engine ---
/// What the rest of Reidcc asks for (`engines::Engine`), so no caller matches on the string "claude".
pub static ENGINE: Claude = Claude;
pub struct Claude;

impl super::Engine for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn tool(&self) -> &'static str {
        "Claude Code"
    }

    fn build(&self, ctx: &Ctx, cfg: &Obj, name: &str, prof: &Obj, extra: &[String], cwd: Option<&str>, prepare: bool) -> R<Launch> {
        build(ctx, cfg, name, prof, extra, cwd, prepare)
    }

    fn exists(&self, _env: &Env, _cwd: &str, id: &str) -> bool {
        crate::session::session_exists(id)
    }

    fn stream_args(&self, _prof: &Obj, turn: &Turn, own: &[String], launch: &mut Launch, resume: Option<&str>) -> Option<String> {
        let argv = &mut launch.argv;
        argv.extend(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"].map(String::from));
        if turn.mode == crate::stream::Mode::ReadOnly {
            argv.extend(["--permission-mode".into(), "default".into(), "--disallowedTools".into()]);
            argv.extend(CLAUDE_WRITE_TOOLS.map(String::from));
        } else {
            if !own.iter().any(|arg| arg.starts_with("--permission-mode") || arg.contains("dangerously")) {
                argv.extend(["--permission-mode".into(), "acceptEdits".into()]); // -p can't ask, so edits are allowed up front
            }
            // edit-only (Part 6), whatever permission mode the profile brings: shell goes through open terminal,
            // so the composer's `edits · no shell` holds
            argv.extend(["--disallowedTools", "Bash", "PowerShell"].map(String::from));
        }
        let (flag, id) = match resume {
            Some(id) => ("--resume", id.to_string()),
            None => ("--session-id", uuid::Uuid::new_v4().to_string()),
        };
        argv.extend([flag.into(), id.clone()]);
        Some(id)
    }

    fn session_resume(&self, _prof: &Obj, extra: &[String], launch: &mut Launch, _cwd: &str, resume: Option<&str>) -> (Option<String>, String) {
        let mut note = String::new();
        let mut sid = None;
        match resume {
            Some("-c") => {
                launch.argv.push("-c".into());
                // Claude picks the session, so there's no id to lock
                note = "This continues Claude's last session in this folder. Reidcc can't lock it: close it first if it's open in another window.".into();
            }
            Some(r) if crate::session::session_exists(r) => {
                launch.argv.extend(["--resume".into(), r.into()]);
                sid = Some(r.to_string());
            }
            Some(_) => note = "That session had no messages yet, so this is a new one.".into(),
            None => {}
        }
        let continuing = extra.iter().any(|a| ["-c", "--continue", "-r", "--resume"].contains(&a.as_str()) || a.starts_with("--resume="));
        if sid.is_none() && !continuing && resume != Some("-c") {
            let id = uuid::Uuid::new_v4().to_string();
            launch.argv.extend(["--session-id".into(), id.clone()]);
            sid = Some(id);
        }
        (sid, note)
    }

    fn parser(&self) -> Box<dyn LineParser> {
        Box::new(Lines::default())
    }

    fn models(&self) -> Vec<String> {
        crate::BASE_MODELS.iter().map(|model| model.to_string()).collect()
    }

    fn own_guard(&self, arg: &str) -> bool {
        let arg = arg.to_lowercase();
        arg.contains("dangerously") || arg == "bypasspermissions"
    }

    fn back(&self) -> &'static str {
        "/reid comes back here"
    }

    fn reid_flag(&self) -> bool {
        true
    }
}

/// Claude's `--output-format stream-json` lines.
#[derive(Default)]
struct Lines {
    /// what the last request sent, i.e. what's in the context now
    context_tokens: Option<u64>,
    /// the ids of the turn's tool calls, in order: an output finds its call by id
    tools: Vec<String>,
}

impl LineParser for Lines {
    fn line(&mut self, json: &Value) -> Vec<Event> {
        match json["type"].as_str().unwrap_or_default() {
            "system" if json["subtype"] == "init" => vec![Event::Started { session_id: text_of(&json["session_id"]) }],
            "stream_event" if json["event"]["delta"]["type"] == "text_delta" => {
                vec![Event::TextDelta { text: text_of(&json["event"]["delta"]["text"]) }]
            }
            "assistant" => {
                let usage = &json["message"]["usage"];
                if usage.is_object() {
                    let tokens = |key: &str| usage[key].as_u64().unwrap_or(0);
                    self.context_tokens = Some(tokens("input_tokens") + tokens("cache_creation_input_tokens") + tokens("cache_read_input_tokens"));
                }
                json["message"]["content"].as_array().into_iter().flatten().filter(|block| block["type"] == "tool_use")
                    .map(|block| {
                        self.tools.push(text_of(&block["id"]));
                        Event::ToolCall { name: text_of(&block["name"]), summary: summary(&block["input"]) }
                    }).collect()
            }
            "user" => json["message"]["content"].as_array().into_iter().flatten().filter(|block| block["type"] == "tool_result")
                .filter_map(|block| {
                    let content = &block["content"]; // a string, or text blocks
                    let text = content.as_str().map(String::from).unwrap_or_else(|| {
                        content.as_array().into_iter().flatten().map(|b| text_of(&b["text"])).collect::<Vec<_>>().join("\n")
                    });
                    tool_output(&self.tools, &text_of(&block["tool_use_id"]), &text)
                }).collect(),
            "result" => {
                let window = json["modelUsage"].as_object().into_iter().flat_map(|models| models.values())
                    .filter_map(|model| model["contextWindow"].as_u64()).max().filter(|size| *size > 0);
                let context_pct = self.context_tokens.zip(window)
                    .map(|(used, size)| ((used as f64 * 100.0 / size as f64).round() as u64).min(100) as u8);
                let mut out = vec![Event::Usage { context_pct, cost_usd: json["total_cost_usd"].as_f64(), tokens: None }];
                if json["is_error"].as_bool() == Some(true) {
                    let message = Some(text_of(&json["result"])).filter(|message| !message.is_empty())
                        .or_else(|| json["errors"].as_array().map(|errors| errors.iter().map(text_of).collect::<Vec<_>>().join("; ")))
                        .filter(|message| !message.is_empty()).unwrap_or_else(|| text_of(&json["subtype"]));
                    out.push(Event::Error(EngineError::Engine { message }));
                }
                out
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_writes_no_temp_files() {
        // SPEC-0.2.7 4.3: the launcher checks a profile as you type; that must not write settings or
        // prompt files it then deletes
        if find_claude().is_err() {
            return; // CI has no Claude Code; the zero-temp preview is checked where it is installed
        }
        let home = std::env::temp_dir().join(format!("reid_preview_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("p.md"), "# persona").unwrap();
        let ctx = Ctx::at(&home.to_string_lossy());
        let cfg = serde_json::json!({"profiles": {"main": {"model": "sonnet", "persona": "p.md", "memory": true}}});
        let prof = cfg["profiles"]["main"].as_object().unwrap();
        let launch = build(&ctx, cfg.as_object().unwrap(), "main", prof, &[], Some(&home.to_string_lossy()), false).unwrap();
        assert!(launch.temps.is_empty(), "a preview writes nothing: {:?}", launch.temps);
        let launch = build(&ctx, cfg.as_object().unwrap(), "main", prof, &[], Some(&home.to_string_lossy()), true).unwrap();
        assert!(!launch.temps.is_empty(), "a real launch writes its prompt file");
        launch.remove_temps();
        let _ = std::fs::remove_dir_all(home);
    }
}
