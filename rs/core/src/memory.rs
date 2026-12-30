//! Long-term memory: the file a profile reads at launch, trimmed to fit.

use crate::{memory_path, on, py, Ctx, Obj, JOURNAL, MEMORY_LIMIT, PINNED};

fn find(hay: &[char], needle: &str) -> Option<usize> {
    let n: Vec<char> = needle.chars().collect();
    hay.windows(n.len()).position(|w| w == &n[..])
}

/// Over the limit: keep the pinned facts and the newest journal lines.
pub fn trim_memory(text: &str, limit: usize) -> String {
    let t: Vec<char> = text.chars().collect();
    if t.len() <= limit {
        return text.to_string();
    }
    if let (Some(_), Some(cut)) = (find(&t, PINNED), find(&t, JOURNAL)) {
        let (head, journal) = (&t[..cut], &t[cut..]);
        let room = limit.saturating_sub(head.len() + 40);
        let mut tail: &[char] = if room > 0 { &journal[journal.len().saturating_sub(room)..] } else { &[] };
        if let Some(nl) = tail.iter().position(|&c| c == '\n') {
            tail = &tail[nl + 1..];
        }
        return format!("{}{JOURNAL}\n- ...(older entries trimmed)\n{}", head.iter().collect::<String>(),
                       tail.iter().collect::<String>());
    }
    format!("...(older memory trimmed)\n{}", t[t.len() - limit..].iter().collect::<String>())
}

/// The starter file a session writes the first time it needs memory. Never overwrites.
pub fn ensure_file(path: &str) -> std::io::Result<()> {
    if py::exists(path) {
        return Ok(());
    }
    if let Some(dir) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(dir)?;
    }
    let (y, m, d, ..) = py::now_local();
    let text = format!("# Long-term memory\n\n{PINNED}\n\n{JOURNAL}\n- {y:04}-{m:02}-{d:02} - memory init\n");
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(text.replace('\n', "\r\n").as_bytes())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// The memory block added to the system prompt, or "" when the profile has no memory.
pub fn memory_block(ctx: &Ctx, cfg: &Obj, prof: &Obj) -> std::io::Result<String> {
    if on(prof, "memory").is_none() {
        return Ok(String::new());
    }
    let path = memory_path(ctx, cfg, Some(prof));
    ensure_file(&path)?;
    let raw = py::read_text(&path, false).map_err(std::io::Error::other)?;
    let text = py::strip(&raw);
    if text.is_empty() {
        return Ok(String::new());
    }
    let limit = on(prof, "memory_limit").and_then(|v| v.as_f64()).map_or(MEMORY_LIMIT, |f| f as usize);
    let text = trim_memory(text, limit);
    Ok(format!(
        "\n\n# ===== LONG-TERM MEMORY =====================================\n\
         # This is what you remember from before. Treat it as true and current.\n\
         # Your memory file lives at:\n#   {}\n\
         # When asked to remember something, or when something worth keeping\n\
         # happens, append it to that file with your file tools: facts under\n\
         # '{PINNED}', dated one-liners under '{JOURNAL}'. Keep it concise.\n\
         # ------------------------------------------------------------\n\n\
         {text}\n# ============================================================\n",
        py::abspath(&path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_keeps_the_pinned_facts_and_the_newest_journal_lines() {
        let mut text = format!("# Memory\n\n{PINNED}\n- The sky is blue.\n\n{JOURNAL}\n");
        for i in 0..200 {
            text += &format!("- 2026-11-{:02} - entry {i} with an accent é\n", (i % 28) + 1);
        }
        let trimmed = trim_memory(&text, 600);
        assert!(trimmed.starts_with("# Memory"), "the head stays");
        assert!(trimmed.contains(PINNED) && trimmed.contains("The sky is blue."), "pinned facts stay: {trimmed}");
        assert!(trimmed.contains("entry 199"), "the newest journal line survives");
        assert!(!trimmed.contains("entry 0 "), "the oldest does not");
        assert!(trimmed.chars().count() <= 680, "the gap line and head are the only slack: {}", trimmed.chars().count());
        // under the limit: untouched, non-ASCII and all
        assert_eq!(trim_memory("short é", 100), "short é");
    }

    #[test]
    fn ensure_file_writes_the_starter_once_and_leaves_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("reid_memory_ensure_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notes.md");
        let p = path.to_string_lossy();
        ensure_file(&p).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        assert!(first.contains("# Long-term memory") && first.contains(PINNED) && first.contains("memory init"), "{first}");
        std::fs::write(&path, "keep me").unwrap();
        ensure_file(&p).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep me");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
