//! Codex: the command for a Codex profile, its sign-in (codex login or a codex\*.toml provider
//! file) and its persona + memory prompt file (vision\SPEC-codex-signin-persona.md).

use super::{apply_env, io, is_claude_model, need, Launch, LineParser};
use crate::stream::{summary, text_of, tool_output, unwrap_shell, Event, EngineError, Tokens, Turn};
use crate::{err, environ, memory, on, on_by_default, json, py, show_path, text, Ctx, Env, Obj, R};
use serde_json::{Number, Value};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

pub const STATUS_LINE: [&str; 5] = ["model-with-reasoning", "current-dir", "context-used", "five-hour-limit", "weekly-limit"];
pub const LOGIN: &str = "codex login";
/// If Codex's own prompt can't be read, persona + memory up to this size go inline.
pub const INLINE_LIMIT: usize = 24000;

/// Reidcc in a Codex session: its status line (Codex only takes its own items) and our tab title.
pub fn ui_settings() -> [String; 2] {
    let items = Value::Array(STATUS_LINE.iter().map(|s| Value::String(s.to_string())).collect());
    [format!("tui.status_line={}", json::compact(&items)), "tui.terminal_title=[]".into()]
}

/// codex.exe and the environment the npm wrapper would set. Never the npm .cmd shim: batch files
/// re-parse arguments through cmd.exe.
pub fn find_codex() -> R<(String, Vec<(String, String)>)> {
    if let Some(shim) = py::which("codex") {
        let pkg = py::join(&py::dirname(&shim), &["node_modules", "@openai", "codex"]);
        let arm = std::env::var("PROCESSOR_ARCHITECTURE").unwrap_or_default().to_uppercase() == "ARM64";
        let triple = if arm { "aarch64-pc-windows-msvc" } else { "x86_64-pc-windows-msvc" };
        let plat = if arm { "codex-win32-arm64" } else { "codex-win32-x64" };
        for exe in [py::join(&pkg, &["node_modules", "@openai", plat, "vendor", triple, "bin", "codex.exe"]),
                    py::join(&pkg, &["vendor", triple, "bin", "codex.exe"])] {
            if py::exists(&exe) {
                return Ok((exe, vec![("CODEX_MANAGED_PACKAGE_ROOT".into(), py::realpath(&pkg)),
                                     ("CODEX_MANAGED_BY_NPM".into(), "1".into())]));
            }
        }
    }
    if let Some(exe) = py::which("codex.exe") {
        return Ok((exe, vec![]));
    }
    // shortcut: a wrapper we can't see through (pnpm, volta, scoop, a .cmd of your own) runs as is, like
    // find_claude; cmd.exe may re-parse odd quotes in its arguments. Look inside more wrappers if one breaks.
    if let Some(shim) = py::which("codex") {
        return Ok((shim, vec![]));
    }
    err("Can't find Codex. Install it (npm install -g @openai/codex), then try again.")
}

/// The environment a `codex login` profile runs with: no stray API key may switch the billing.
pub fn login_env() -> R<(String, Env)> {
    let (exe, wrapper) = find_codex()?;
    let mut env = environ();
    env.extend(wrapper);
    for k in ["OPENAI_API_KEY", "CODEX_API_KEY"] {
        env.shift_remove(k);
    }
    Ok((exe, env))
}

/// subprocess.run(argv, capture_output=True, text=True, errors="replace", timeout=...):
/// (exit code, stdout, stderr), or None if it couldn't start or timed out.
pub fn run_capture(argv: &[String], env: &Env, cwd: Option<&str>, timeout: Duration) -> Option<(i32, String, String)> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]).env_clear().envs(env).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW); // CREATE_NO_WINDOW
    if let Some(c) = cwd.filter(|c| !c.is_empty()) {
        cmd.current_dir(c);
    }
    let mut child = cmd.spawn().ok()?;
    let mut pipes = [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
                     child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)];
    let readers: Vec<_> = pipes.iter_mut().map(|p| {
        let mut p = p.take();
        std::thread::spawn(move || {
            let mut buf = vec![];
            if let Some(p) = p.as_mut() {
                let _ = p.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).replace("\r\n", "\n").replace('\r', "\n")
        })
    }).collect();
    let deadline = Instant::now() + timeout;
    let code = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code().unwrap_or(1),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut out = readers.into_iter().map(|r| r.join().unwrap_or_default());
    Some((code, out.next().unwrap_or_default(), out.next().unwrap_or_default()))
}

/// What `codex login status` says, in screen words; cached per CODEX_HOME (it takes about a
/// second). None when Codex can't be asked.
pub fn login(ctx: &Ctx, refresh: bool) -> Option<String> {
    let key = std::env::var("CODEX_HOME").unwrap_or_default();
    if !refresh {
        if let Some(s) = ctx.codex_login.lock().unwrap().get(&key) {
            return Some(s.clone());
        }
    }
    let (exe, env) = login_env().ok()?;
    let (code, out, errs) = run_capture(&[exe, "login".into(), "status".into()], &env, None, Duration::from_secs(15))?;
    let all = (out + &errs).to_lowercase();
    let s = if code != 0 || all.contains("not logged in") {
        "not signed in"
    } else if all.contains("chatgpt") {
        "ChatGPT"
    } else if all.contains("api key") {
        "API key"
    } else {
        "signed in"
    };
    ctx.codex_login.lock().unwrap().insert(key, s.into());
    Some(s.into())
}

pub fn login_cached(ctx: &Ctx) -> Option<String> {
    ctx.codex_login.lock().unwrap().get(&std::env::var("CODEX_HOME").unwrap_or_default()).cloned()
}

pub fn login_label(ctx: &Ctx) -> String {
    if find_codex().is_err() {
        return format!("{LOGIN} · not installed");
    }
    format!("{LOGIN} · {}", login_cached(ctx).unwrap_or_else(|| "checking…".into()))
}

/// Cache an answer `login()` got elsewhere (the GUI asks on a background thread with its own Ctx).
pub fn login_store(ctx: &Ctx, status: &str) {
    ctx.codex_login.lock().unwrap().insert(std::env::var("CODEX_HOME").unwrap_or_default(), status.into());
}

// ----------------------------------------------------------------- toml ---
/// JSON strings are TOML basic strings, except TOML also forbids a raw DEL.
pub fn toml_str(s: &str) -> String {
    json::quote(s).replace('\x7f', "\\u007f")
}

pub(crate) fn toml_key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        k.to_string()
    } else {
        toml_str(k)
    }
}

fn iso(d: &toml::value::Datetime, sep: char) -> String {
    let mut s = String::new();
    if let Some(date) = &d.date {
        s += &format!("{:04}-{:02}-{:02}", date.year, date.month, date.day);
    }
    if let Some(t) = &d.time {
        if d.date.is_some() {
            s.push(sep);
        }
        s += &format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second);
        let micro = t.nanosecond / 1000;
        if micro != 0 {
            s += &format!(".{micro:06}");
        }
    }
    match &d.offset {
        Some(toml::value::Offset::Z) => s += "+00:00",
        Some(toml::value::Offset::Custom { minutes }) => {
            let m = minutes.unsigned_abs();
            s += &format!("{}{:02}:{:02}", if *minutes < 0 { '-' } else { '+' }, m / 60, m % 60);
        }
        None => {}
    }
    s
}

fn toml_value(v: &toml::Value) -> String {
    match v {
        toml::Value::Boolean(b) => if *b { "true" } else { "false" }.into(),
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => py::float_repr(*f),
        toml::Value::Array(a) => format!("[{}]", a.iter().map(toml_value).collect::<Vec<_>>().join(", ")),
        toml::Value::Table(t) => format!("{{{}}}", t.iter().map(|(k, x)| format!("{} = {}", toml_key(k), toml_value(x)))
            .collect::<Vec<_>>().join(", ")),
        toml::Value::Datetime(d) => iso(d, 'T'),
        toml::Value::String(s) => toml_str(s),
    }
}

/// Python's str() of a TOML value (an [env] entry).
fn toml_py_str(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => s.clone(),
        toml::Value::Boolean(b) => if *b { "True" } else { "False" }.into(),
        toml::Value::Datetime(d) => iso(d, ' '),
        other => toml_value(other),
    }
}

/// A codex\*.toml sign-in file -> (["key=value", ...] for -c, env). Tables become dotted keys so
/// they merge into Reid's Codex config instead of replacing it; [env] goes into the environment.
pub type Pairs = Vec<(String, String)>;
pub fn provider(path: &str) -> R<(Pairs, Pairs)> {
    let raw = std::fs::read(path).map_err(io)?;
    // The wording is toml's, not tomllib's (a known stage-0 gap); the location matches Python's.
    let located = |s: &str, e: toml::de::Error| match e.span() {
        Some(sp) => {
            let before = &s[..sp.start.min(s.len())];
            let line = before.matches('\n').count() + 1;
            let col = before.chars().rev().take_while(|&c| c != '\n').count() + 1;
            format!("{} (at line {line}, column {col})", e.message())
        }
        None => e.message().to_string(),
    };
    let parsed = std::str::from_utf8(&raw).map_err(|e| e.to_string())
        .and_then(|s| s.parse::<toml::Table>().map_err(|e| located(s, e)));
    let mut data = parsed.map_err(|e| crate::ReidError(format!("{} isn't valid TOML ({e}). Fix it, then try again.", show_path(path))))?;
    let env = match data.remove("env") {
        None => vec![],
        Some(toml::Value::Table(t)) => t.iter().map(|(k, v)| (k.clone(), toml_py_str(v))).collect(),
        Some(_) => return err(format!("{}: [env] has to be a table of NAME = \"value\". Fix it, then try again.", show_path(path))),
    };
    let mut pairs = vec![];
    fn walk(prefix: &str, t: &toml::Table, pairs: &mut Vec<(String, String)>) {
        for (k, v) in t {
            let key = format!("{prefix}{}", toml_key(k));
            match v {
                toml::Value::Table(sub) if !sub.is_empty() => walk(&format!("{key}."), sub, pairs),
                _ => pairs.push((key, toml_value(v))),
            }
        }
    }
    walk("", &data, &mut pairs);
    Ok((pairs, env))
}

// ----------------------------------------------------------------- args ---
/// The extra args that change Codex's config (and so its own prompt).
fn config_args(args: &[String]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if ["-c", "--config", "-p", "--profile", "--enable", "--disable"].contains(&a.as_str()) && i + 1 < args.len() {
            out.extend([a.clone(), args[i + 1].clone()]);
            i += 2;
            continue;
        }
        let short = a.chars().count() > 2 && (a.starts_with("-c") || a.starts_with("-p")) && !a.starts_with("--");
        if ["--config=", "--profile=", "--enable=", "--disable="].iter().any(|p| a.starts_with(p)) || short {
            out.push(a.clone());
        }
        i += 1;
    }
    out
}

fn config_keys(args: &[String]) -> Vec<String> {
    let mut keys = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut kv = None;
        if (a == "-c" || a == "--config") && i + 1 < args.len() {
            kv = Some(args[i + 1].clone());
            i += 1;
        } else if let Some(rest) = a.strip_prefix("--config=") {
            kv = Some(rest.to_string());
        } else if a.starts_with("-c") && a.chars().count() > 2 && !a.starts_with("--") {
            kv = Some(a[2..].to_string());
        }
        if let Some(kv) = kv {
            keys.push(py::strip(kv.split('=').next().unwrap_or("")).to_string());
        }
        i += 1;
    }
    keys
}

/// codex\prompts\<profile>.md; names that aren't plain get a short hash so two can't collide.
pub fn prompt_path(ctx: &Ctx, name: &str) -> String {
    prompt_file(&py::join(&ctx.codex_dir, &["prompts"]), name)
}

/// `dir\<profile>.md`, the slug rule above (OpenCode's prompt files use it too).
pub(crate) fn prompt_file(dir: &str, name: &str) -> String {
    let (mut slug, mut run) = (String::new(), false);
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            slug.push(c);
            run = false;
        } else if !run {
            slug.push('-'); // a run of other characters becomes one "-"
            run = true;
        }
    }
    let mut slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        slug = "profile".into();
    }
    if slug != name {
        slug = format!("{slug}-{}", &py::sha1_hex(name)[..6]);
    }
    py::join(dir, &[&format!("{slug}.md")])
}

/// Codex's own prompt ("You are Codex…") for these settings, via `codex debug prompt-input` (no
/// model call). Cached in codex\prompts\.base-<key>.md until Codex, the settings or
/// ~/.codex/config.toml change. None if it can't be read.
fn base_prompt(ctx: &Ctx, exe: &str, env: &Env, pre: &[String], cwd: Option<&str>) -> Option<String> {
    let home = codex_home(env);
    let conf = py::join(&home, &["config.toml"]);
    let meta = std::fs::metadata(exe).ok()?;
    let mtime = py::getmtime(exe)?;
    let conf_m = if py::exists(&conf) { Value::Number(Number::from_f64(py::getmtime(&conf)?)?) } else { Value::from(0) };
    let key_src = Value::Array(vec![Value::from(meta.len()), Value::Number(Number::from_f64(mtime)?),
                                    Value::Array(pre.iter().map(|s| Value::String(s.clone())).collect()), conf_m,
                                    Value::String(home.clone())]);
    let key = &py::sha1_hex(&json::compact(&key_src))[..16];
    let dir = py::join(&ctx.codex_dir, &["prompts"]);
    let cache = py::join(&dir, &[&format!(".base-{key}.md")]);
    if py::exists(&cache) {
        return py::read_text(&cache, true).ok();
    }
    let mut argv = vec![exe.to_string()];
    argv.extend(pre.iter().cloned());
    argv.extend(["debug".into(), "prompt-input".into()]);
    let (code, out, _) = run_capture(&argv, env, cwd, Duration::from_secs(10))?;
    let items = if code == 0 { json::load(&out).ok()? } else { Value::Array(vec![]) };
    let mut base = None;
    for it in items.as_array().into_iter().flatten() {
        if it.get("type").and_then(Value::as_str) == Some("message") && it.get("role").and_then(Value::as_str) == Some("developer") {
            let t: String = it.get("content").and_then(Value::as_array).into_iter().flatten()
                .filter_map(|c| c.get("text").and_then(Value::as_str)).collect();
            if !py::strip(&t).is_empty() && !t.trim_start_matches(py::isspace).starts_with('<') {
                base = Some(t); // the others are <skills_…>, <multi_agent_…>
                break;
            }
        }
    }
    let base = base?;
    std::fs::create_dir_all(&dir).ok()?;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let now = std::time::SystemTime::now();
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(".base-") && n.ends_with(".md") {
                let old = e.metadata().ok().and_then(|m| m.modified().ok())
                    .and_then(|m| now.duration_since(m).ok()).is_some_and(|d| d.as_secs() > 30 * 86400);
                if old {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
    py::write_text(&cache, &base, true).ok()?;
    Some(base)
}

/// Codex's own folder for a launch: CODEX_HOME, else ~/.codex.
pub(crate) fn codex_home(env: &Env) -> String {
    env.get("CODEX_HOME").filter(|h| !h.is_empty()).cloned().unwrap_or_else(|| py::expanduser("~/.codex"))
}

/// Codex's thread files: sessions\YYYY\MM\DD\rollout-<time>-<thread id>.jsonl.
fn thread_files(env: &Env) -> Vec<PathBuf> {
    let mut level = vec![PathBuf::from(py::join(&codex_home(env), &["sessions"]))];
    for _ in 0..3 {
        level = level.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    }
    level.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("rollout-") && n.ends_with(".jsonl") }))
        .collect()
}

pub fn thread_exists(env: &Env, id: &str) -> bool {
    !id.is_empty() && thread_files(env).iter().any(|p| p.to_string_lossy().ends_with(&format!("-{id}.jsonl")))
}

/// `sessions\YYYY\MM\DD` for a day `back` days from today (local, as Codex names them).
fn day_dir(env: &Env, back: i64) -> PathBuf {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    // civil date -> days since 1970-01-01 and back (Howard Hinnant), so month and year ends just work
    let (y, m, d) = (st.wYear as i64, st.wMonth as i64, st.wDay as i64);
    let z = days_from_civil(y, m, d) - back + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    PathBuf::from(py::join(&codex_home(env), &["sessions", &format!("{year:04}"), &format!("{month:02}"), &format!("{day:02}")]))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The thread a running Codex writes: a thread file changed since `since` and held open by `root` or a
/// process under it, so two windows in one folder each find their own (never "the newest thread").
/// Subagent threads (guardian…) are skipped. `skip` keeps files already known to be someone else's.
pub fn thread_of(env: &Env, root: u32, since: SystemTime, skip: &mut HashSet<PathBuf>) -> Option<String> {
    // today and yesterday only: a session's thread file is created when it starts, and this looks while
    // it runs, so a window left open for days is the one case it would miss (SPEC-0.2.7 4.3c)
    let recent: Vec<PathBuf> = [0, 1].iter().map(|back| day_dir(env, *back)).filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten()
        .map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("rollout-") && n.ends_with(".jsonl") }))
        .collect();
    for p in recent {
        if skip.contains(&p) || std::fs::metadata(&p).and_then(|m| m.modified()).map_or(true, |m| m < since) {
            continue;
        }
        if !crate::win::file_holders(&p.to_string_lossy()).iter().any(|&h| crate::win::descends_from(h, root)) {
            skip.insert(p); // another session's (or a finished one's): it never becomes ours
            continue;
        }
        let pl = session_meta(&p)?;
        if helper_thread(&pl) {
            skip.insert(p);
            continue;
        }
        return pl.get("id").and_then(Value::as_str).map(str::to_string);
    }
    None
}

/// The thread a Codex that already exited made, when thread_of never saw it (a message, then Ctrl+C
/// within the second between looks): the one thread file in `cwd` created since `since` that nothing holds
/// open. Created, not changed: a window that just quit there touched its own old thread. thread_of's skip
/// list isn't used, since it may hold this one (seen while Codex had it closed). Two candidates: none.
pub fn thread_left(env: &Env, cwd: &str, since: SystemTime) -> Option<String> {
    let same = |a: &str, b: &str| py::normcase(a.trim_end_matches('\\')) == py::normcase(b.trim_end_matches('\\'));
    let mut found = thread_files(env).into_iter()
        .filter(|p| std::fs::metadata(p).and_then(|m| m.created()).is_ok_and(|m| m >= since))
        .filter(|p| crate::win::file_holders(&p.to_string_lossy()).is_empty())
        .filter_map(|p| session_meta(&p))
        .filter(|pl| !helper_thread(pl) && pl.get("cwd").and_then(Value::as_str).is_some_and(|c| same(c, cwd)))
        .filter_map(|pl| pl.get("id").and_then(Value::as_str).map(str::to_string));
    let id = found.next()?;
    found.next().is_none().then_some(id)
}

/// A thread file's first line: {"type":"session_meta","payload":{"id":…,"cwd":…}}.
fn session_meta(path: &Path) -> Option<Value> {
    let mut first = String::new();
    let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(std::fs::File::open(path).ok()?), &mut first);
    json::load(&first).ok()?.get("payload").cloned()
}

/// {"source": {"subagent": …}}: a helper thread (guardian…), not the session's own.
fn helper_thread(payload: &Value) -> bool {
    payload.get("source").is_some_and(Value::is_object)
}

/// Codex's command. `prepare` writes the prompt file (and may read Codex's own prompt, ~1 s the
/// first time); previews pass false and get the same command without touching anything.
pub fn build(ctx: &Ctx, cfg: &Obj, name: &str, prof: &Obj, extra: &[String], cwd: Option<&str>, prepare: bool) -> R<Launch> {
    super::refuse_claude_only(prof, name, "Codex")?;
    crate::proxy::plan(ctx, prof)?; // validates the proxy field
    let model = text(prof, "model");
    if is_claude_model(&model) {
        return err(format!("{model} is a Claude model. Clear the model to use Codex's default, or type a Codex model."));
    }
    let settings = text(prof, "settings");
    if !settings.is_empty() && !settings.to_lowercase().ends_with(".toml") {
        return err(format!("{settings} is a Claude sign-in file. Pick a Codex one, or use codex login."));
    }
    let ppath = match text(prof, "persona") {
        p if p.is_empty() => String::new(),
        p => need(ctx, name, &p, "persona file")?,
    };
    let prompt_on = !ppath.is_empty() || on(prof, "memory").is_some();

    let mut args = crate::args(prof);
    args.extend(extra.iter().cloned());
    for a in &args {
        if a == "-C" || a == "--cd" || a.starts_with("--cd=") || (a.starts_with("-C") && a.chars().count() > 2) {
            return err("Leave -C / --cd out of the extra args: Codex opens in the folder you picked.");
        }
    }
    for k in config_keys(&args) {
        if prompt_on && (k == "model_instructions_file" || k == "developer_instructions") {
            return err(format!("Leave {k} out of the extra args: it would replace the persona."));
        }
        if !settings.is_empty() && k == "model_provider" {
            return err("Leave model_provider out of the extra args: the sign-in file sets it.");
        }
    }

    let mut pre: Vec<String> = if model.is_empty() { vec![] } else { vec!["-m".into(), model.clone()] };
    let (exe, mut env) = if !settings.is_empty() {
        let (exe, wrapper) = find_codex()?;
        let mut env = environ();
        env.extend(wrapper);
        let (pairs, penv) = provider(&need(ctx, name, &settings, "sign-in file")?)?;
        for (k, v) in pairs {
            if model.is_empty() || k != "model" {
                pre.extend(["-c".into(), format!("{k}={v}")]); // the profile's own model wins
            }
        }
        env.extend(penv);
        (exe, env)
    } else {
        let (exe, env) = login_env()?;
        if prepare && matches!(login_cached(ctx).as_deref(), None | Some("not signed in")) {
            login(ctx, true);
        }
        if login_cached(ctx).as_deref() == Some("not signed in") {
            return err("Codex isn't signed in. Run codex login in a terminal, then try again.");
        }
        (exe, env)
    };
    apply_env(&mut env, prof);

    let mut argv = vec![exe.clone()];
    argv.extend(pre.iter().cloned());
    let ui = ui_settings();
    for s in if on_by_default(prof, "statusline") { &ui[..] } else { &ui[1..] } {
        argv.extend(["-c".into(), s.clone()]); // before the extra args, so a -c of your own there still wins
    }
    argv.extend(super::tuning::codex_args(prof, &codex_home(&env)));
    if prompt_on {
        let mut pfile = Some(prompt_path(ctx, name));
        let mut setting = format!("model_instructions_file={}", toml_str(&pfile.as_ref().unwrap().replace('\\', "/")));
        if prepare {
            let persona = if ppath.is_empty() { String::new() } else { py::read_text(&ppath, false).map_err(crate::ReidError)? };
            let mut body = format!("{}\n", (persona.clone() + &memory::memory_block(ctx, cfg, prof).map_err(io)?).trim_matches('\n'));
            if persona.is_empty() || text(prof, "mode") != "replace" {
                // add mode: Codex's own prompt first, untouched, then the persona and memory
                let mut pa = pre.clone();
                pa.extend(config_args(&args));
                match base_prompt(ctx, &exe, &env, &pa, cwd) {
                    Some(base) => body = format!("{}\n\n{body}", base.trim_end_matches('\n')),
                    None if body.chars().count() <= INLINE_LIMIT => {
                        setting = format!("developer_instructions={}", toml_str(&body));
                        pfile = None;
                    }
                    None => return err("Couldn't read Codex's own prompt to add the persona to. Use replace mode, or update Reidcc."),
                }
            }
            if let Some(p) = &pfile {
                std::fs::create_dir_all(py::dirname(p)).map_err(io)?;
                py::write_text(p, &body, true).map_err(io)?; // \n only: \r\n would change the text
            }
        }
        argv.extend(["-c".into(), setting]);
    }
    argv.extend(args);
    Ok(Launch { argv, env, temps: vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_label_says_not_installed_when_codex_is_missing() {
        if find_codex().is_ok() {
            return;
        }
        let ctx = Ctx::at(&std::env::temp_dir().to_string_lossy());
        assert_eq!(login_label(&ctx), "codex login · not installed");
    }

    #[test]
    fn thread_left_finds_the_one_unheld_thread_in_the_folder() {
        let home = std::env::temp_dir().join(format!("reid_codex_threads_{}", std::process::id()));
        let day = home.join("sessions").join("2026").join("11").join("26");
        std::fs::create_dir_all(&day).unwrap();
        let work = home.join("work").to_string_lossy().into_owned();
        let write = |id: &str, cwd: &str, source: &str| {
            let meta = serde_json::json!({"type": "session_meta", "payload": {"id": id, "cwd": cwd, "source": serde_json::from_str::<Value>(source).unwrap()}});
            std::fs::write(day.join(format!("rollout-2026-11-26T20-00-00-{id}.jsonl")), format!("{meta}\n")).unwrap();
        };
        let env: Env = [("CODEX_HOME".to_string(), home.to_string_lossy().into_owned())].into_iter().collect();
        let since = SystemTime::now() - Duration::from_secs(2);
        write("t-other", r"C:\elsewhere", "\"cli\"");
        write("t-helper", &work, "{\"subagent\": \"guardian\"}");
        assert_eq!(thread_left(&env, &work, since), None);
        write("t-mine", &format!("{work}\\"), "\"cli\"");
        assert_eq!(thread_left(&env, &work, since).as_deref(), Some("t-mine"));
        // a second candidate in the folder: can't tell which was ours
        write("t-mine-too", &work, "\"cli\"");
        assert_eq!(thread_left(&env, &work, since), None);
        let _ = std::fs::remove_dir_all(&home);
    }
}

// ---------------------------------------------------------------- engine ---
/// What the rest of Reidcc asks for (`engines::Engine`).
pub static ENGINE: Codex = Codex;
pub struct Codex;

impl super::Engine for Codex {
    fn name(&self) -> &'static str {
        "codex"
    }

    fn tool(&self) -> &'static str {
        "Codex"
    }

    fn build(&self, ctx: &Ctx, cfg: &Obj, name: &str, prof: &Obj, extra: &[String], cwd: Option<&str>, prepare: bool) -> R<Launch> {
        build(ctx, cfg, name, prof, extra, cwd, prepare)
    }

    fn exists(&self, env: &Env, _cwd: &str, id: &str) -> bool {
        thread_exists(env, id)
    }

    fn stream_args(&self, _prof: &Obj, turn: &Turn, own: &[String], launch: &mut Launch, resume: Option<&str>) -> Option<String> {
        let argv = &mut launch.argv;
        argv.extend(["exec", "--json", "--skip-git-repo-check"].map(String::from));
        let sandbox = if turn.mode == crate::stream::Mode::ReadOnly {
            Some("read-only")
        } else if own.iter().any(|arg| self.own_guard(arg)) {
            None // the profile chose its own
        } else {
            Some("workspace-write")
        };
        if let Some(sandbox) = sandbox {
            argv.extend(["-c".into(), format!("sandbox_mode=\"{sandbox}\"")]);
        }
        if turn.mode == crate::stream::Mode::ReadOnly {
            // with approvals on, Codex's auto-reviewer can wave a patch past the read-only sandbox
            argv.extend(["-c".into(), "approval_policy=\"never\"".into()]);
        }
        if let Some(id) = resume {
            argv.extend(["resume".into(), id.into()]);
        }
        argv.push("-".into()); // the prompt comes on stdin
        resume.map(String::from)
    }

    fn session_resume(&self, _prof: &Obj, _extra: &[String], launch: &mut Launch, _cwd: &str, resume: Option<&str>) -> (Option<String>, String) {
        let mut note = String::new();
        let mut sid = None;
        if let Some(r) = resume {
            // right after codex.exe, so the profile's own flags go to the resumed session
            let known = r != "-c" && thread_exists(&launch.env, r);
            launch.argv.splice(1..1, ["resume".to_string(), if known { r.into() } else { "--last".into() }]);
            if known {
                sid = Some(r.to_string());
            } else if r != "-c" {
                note = "That Codex session isn't there any more, so this continues the last one in this folder.".into();
            }
        }
        (sid, note)
    }

    fn parser(&self) -> Box<dyn LineParser> {
        Box::new(Lines::default())
    }

    fn models(&self) -> Vec<String> {
        vec![] // Codex's models come from the other profiles that use it
    }

    fn own_guard(&self, arg: &str) -> bool {
        let arg = arg.to_lowercase();
        arg.contains("dangerously") || arg.contains("sandbox") || arg.contains("approval")
            || ["--yolo", "--full-auto", "-s", "-a"].contains(&arg.as_str())
    }

    fn back(&self) -> &'static str {
        "codex · /quit comes back here"
    }
}

/// `codex exec --json` lines.
#[derive(Default)]
struct Lines {
    /// the ids of the turn's tool calls, in order
    tools: Vec<String>,
}

impl LineParser for Lines {
    fn line(&mut self, json: &Value) -> Vec<Event> {
        let item = &json["item"];
        let kind = (json["type"].as_str().unwrap_or_default(), item["type"].as_str().unwrap_or_default());
        if matches!(kind, ("item.started", "command_execution" | "file_change" | "mcp_tool_call") | ("item.completed", "web_search")) {
            self.tools.push(text_of(&item["id"])); // every tool call, so an output's place counts right
        }
        let event = match kind {
            ("thread.started", _) => Event::Started { session_id: text_of(&json["thread_id"]) },
            ("item.completed", "agent_message") => Event::TextDelta { text: text_of(&item["text"]) },
            ("item.started", "command_execution") => Event::ToolCall {
                name: "shell".into(),
                summary: summary(&Value::String(unwrap_shell(&text_of(&item["command"])))),
            },
            ("item.started", "file_change") => Event::ToolCall {
                name: "patch".into(),
                summary: item["changes"].as_array().into_iter().flatten()
                    .map(|change| format!("{} {}", text_of(&change["kind"]), text_of(&change["path"]))).collect::<Vec<_>>().join(", "),
            },
            ("item.started", "mcp_tool_call") => Event::ToolCall {
                name: format!("{}.{}", text_of(&item["server"]), text_of(&item["tool"])),
                summary: summary(&item["arguments"]),
            },
            ("item.completed", "web_search") => Event::ToolCall { name: "web_search".into(), summary: text_of(&item["query"]) },
            ("item.completed", "command_execution") => {
                return tool_output(&self.tools, &text_of(&item["id"]), &text_of(&item["aggregated_output"])).into_iter().collect()
            }
            // exec --json has token counts (the thread's total so far), but no context window or cost
            ("turn.completed", _) => Event::Usage { context_pct: None, cost_usd: None, tokens: Tokens::from_codex(&json["usage"]) },
            ("turn.failed", _) => Event::Error(EngineError::Engine { message: text_of(&json["error"]["message"]) }),
            ("error", _) => Event::Error(EngineError::Engine { message: text_of(&json["message"]) }),
            _ => return vec![],
        };
        vec![event]
    }
}

#[cfg(test)]
mod day_tests {
    use super::days_from_civil;

    #[test]
    fn civil_days_run_from_the_epoch_and_cross_month_and_year_ends() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 2, 29), 11016);
        assert_eq!(days_from_civil(2026, 11, 28), 20785);
        assert_eq!(days_from_civil(2027, 1, 1), 20819);
        assert_eq!(days_from_civil(2026, 3, 1) - 1, days_from_civil(2026, 2, 28), "the day before March 1");
    }
}
