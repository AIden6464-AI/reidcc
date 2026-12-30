//! The Win32 calls Reidcc makes: full paths, PATH from the registry, the console, local time,
//! kill-on-close Job Objects (the proxy), Ctrl+C, and opening a file the way Explorer would.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HANDLE, TRUE};

pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn full_path_name(p: &str) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::GetFullPathNameW;
    let w = wide(p);
    let mut buf = vec![0u16; 1024];
    loop {
        let n = unsafe { GetFullPathNameW(w.as_ptr(), buf.len() as u32, buf.as_mut_ptr(), std::ptr::null_mut()) } as usize;
        if n == 0 {
            return None;
        }
        if n < buf.len() {
            return Some(String::from_utf16_lossy(&buf[..n]));
        }
        buf.resize(n + 1, 0);
    }
}

pub fn need_current_dir_for_exe(name: &str) -> bool {
    use windows_sys::Win32::System::Environment::NeedCurrentDirectoryForExePathW;
    unsafe { NeedCurrentDirectoryForExePathW(wide(name).as_ptr()) != 0 }
}

/// A string value (REG_SZ or REG_EXPAND_SZ), unexpanded.
fn reg_str(root: windows_sys::Win32::System::Registry::HKEY, key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::*;
    let (k, v) = (wide(key), wide(value));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut size = 0u32;
    unsafe {
        if RegGetValueW(root, k.as_ptr(), v.as_ptr(), flags, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) != 0 {
            return None;
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        let mut size2 = (buf.len() * 2) as u32;
        if RegGetValueW(root, k.as_ptr(), v.as_ptr(), flags, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size2) != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

/// A string value under HKEY_CURRENT_USER.
pub fn hkcu_str(key: &str, value: &str) -> Option<String> {
    reg_str(windows_sys::Win32::System::Registry::HKEY_CURRENT_USER, key, value)
}

/// The raw (unexpanded) Path value of the machine and user environments, machine first.
pub fn registry_paths() -> Vec<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    [(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"), (HKEY_CURRENT_USER, "Environment")]
        .into_iter().filter_map(|(root, key)| reg_str(root, key, "Path")).collect()
}

/// The user environment's raw Path value ("" when it has none).
pub fn user_path() -> String {
    hkcu_str("Environment", "Path").unwrap_or_default()
}

/// Write the user environment's Path, keeping the value's type (REG_EXPAND_SZ when there's none yet),
/// and tell running apps, so terminals opened from now on see it.
pub fn set_user_path(value: &str) -> bool {
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
    let (k, v, data) = (wide("Environment"), wide("Path"), wide(value));
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, KEY_SET_VALUE | KEY_QUERY_VALUE, &mut key) != 0 {
            return false;
        }
        let mut ty = 0u32;
        let found = RegQueryValueExW(key, v.as_ptr(), std::ptr::null(), &mut ty, std::ptr::null_mut(), std::ptr::null_mut()) == 0;
        let ty = if found && ty == REG_SZ { REG_SZ } else { REG_EXPAND_SZ };
        let ok = RegSetValueExW(key, v.as_ptr(), 0, ty, data.as_ptr().cast(), (data.len() * 2) as u32) == 0;
        RegCloseKey(key);
        let env = wide("Environment");
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, env.as_ptr() as isize, SMTO_ABORTIFHUNG, 2000, std::ptr::null_mut());
        ok
    }
}

/// How many other processes run one of `names` (e.g. "reid.exe") from the folder `dir`.
pub fn running_in(dir: &str, names: &[&str]) -> usize {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    let (me, want) = (std::process::id(), crate::py::normcase(dir));
    let mut n = 0;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 {
            return 0;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let exe = String::from_utf16_lossy(&e.szExeFile[..len]);
            if e.th32ProcessID != me && names.iter().any(|w| w.eq_ignore_ascii_case(&exe)) {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, e.th32ProcessID);
                if !h.is_null() {
                    let mut buf = [0u16; 1024];
                    let mut size = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) != 0
                        && crate::py::normcase(&crate::py::dirname(&String::from_utf16_lossy(&buf[..size as usize]))) == want {
                        n += 1;
                    }
                    CloseHandle(h);
                }
            }
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    n
}

/// Is `pid` the process `root` or one started under it (cmd → node → codex.exe)?
pub fn descends_from(pid: u32, root: u32) -> bool {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut parent = std::collections::HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            parent.insert(e.th32ProcessID, e.th32ParentProcessID);
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    let mut p = pid;
    for _ in 0..16 { // a reused parent pid can make a loop
        if p == root {
            return true;
        }
        match parent.get(&p) {
            Some(&q) if q != 0 && q != p => p = q,
            _ => return false,
        }
    }
    false
}

/// The processes that have `path` open, by Windows' Restart Manager.
pub fn file_holders(path: &str) -> Vec<u32> {
    use windows_sys::Win32::System::RestartManager::*;
    let mut out = vec![];
    unsafe {
        let (mut h, mut key) = (0u32, [0u16; CCH_RM_SESSION_KEY as usize + 1]);
        if RmStartSession(&mut h, 0, key.as_mut_ptr()) != 0 {
            return out;
        }
        let p = wide(path);
        let files = [p.as_ptr()];
        if RmRegisterResources(h, 1, files.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) == 0 {
            // the first call asks how many slots are needed; ERROR_MORE_DATA means `need` grew between
            // the ask and the list, so grow and ask again (SPEC-0.2.7 4.3e). Three tries is plenty.
            let mut need = 0u32;
            let mut why = 0u32;
            for _ in 0..3 {
                let count = need.max(8) as usize;
                let mut infos: Vec<RM_PROCESS_INFO> = (0..count).map(|_| std::mem::zeroed()).collect();
                let mut n = count as u32;
                match RmGetList(h, &mut need, &mut n, infos.as_mut_ptr(), &mut why) {
                    0 => {
                        out = infos[..n as usize].iter().map(|i| i.Process.dwProcessId).collect();
                        break;
                    }
                    windows_sys::Win32::Foundation::ERROR_MORE_DATA => continue,
                    _ => break,
                }
            }
        }
        RmEndSession(h);
    }
    out
}

pub fn local_time() -> (u16, u16, u16, u16, u16, u16) {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

// -------------------------------------------------------------- console ---
use windows_sys::Win32::System::Console::*;

pub fn enable_vt() {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut m = 0u32;
        if GetConsoleMode(h, &mut m) != 0 {
            SetConsoleMode(h, m | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}

pub type ConsoleModes = Vec<(HANDLE, u32)>;

pub fn console_save() -> ConsoleModes {
    let mut saved = vec![];
    for n in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE] {
        unsafe {
            let h = GetStdHandle(n);
            let mut m = 0u32;
            if GetConsoleMode(h, &mut m) != 0 {
                saved.push((h, m));
            }
        }
    }
    saved
}

/// Put the console modes back and drop keys typed while the session was ending.
pub fn console_restore(saved: &ConsoleModes) {
    unsafe {
        for (h, m) in saved {
            SetConsoleMode(*h, *m);
        }
        FlushConsoleInputBuffer(GetStdHandle(STD_INPUT_HANDLE));
    }
}

/// A console that a shell shares with us lists 2+ processes; one made just for us lists only us.
pub fn launched_from_terminal() -> bool {
    let mut procs = [0u32; 16];
    unsafe { GetConsoleProcessList(procs.as_mut_ptr(), 16) > 1 }
}

unsafe extern "system" fn ignore_ctrl_c(kind: u32) -> BOOL {
    (kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT) as BOOL
}

/// Ctrl+C belongs to the session while it runs (not inherited by it, unlike a NULL handler).
pub fn ignore_ctrl_c_while(on: bool) {
    unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl_c), if on { TRUE } else { 0 }) };
}

// ------------------------------------------------------------------ job ---
/// Put a suspended process in a kill-on-close Job Object, then resume it. mitmdump.exe starts
/// python.exe; starting suspended means that child is born in the job too. Returns the job.
/// # Safety
/// `process` must be a live process handle; the job owns the process tree from here on.
pub unsafe fn job_kill_on_close(process: HANDLE) -> Option<HANDLE> {
    use windows_sys::Win32::System::JobObjects::*;
    #[link(name = "ntdll")]
    extern "system" {
        fn NtResumeProcess(h: HANDLE) -> i32;
    }
    let job = unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = !job.is_null()
            && SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _,
                                       std::mem::size_of_val(&info) as u32) != 0
            && AssignProcessToJobObject(job, process) != 0;
        if ok { Some(job) } else {
            if !job.is_null() {
                CloseHandle(job);
            }
            None
        }
    };
    unsafe { NtResumeProcess(process) }; // always resume, job or not
    job
}

/// # Safety
/// `job` must be a job handle from `job_kill_on_close`, and not used again after this.
pub unsafe fn job_kill(job: HANDLE) {
    use windows_sys::Win32::System::JobObjects::TerminateJobObject;
    unsafe {
        TerminateJobObject(job, 0);
        CloseHandle(job);
    }
}

/// Is process `pid` still running? Access denied means it exists.
pub fn pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}

// ---------------------------------------------------------------- shell ---
/// os.startfile: open with the file's default program. True when Windows started a handler.
pub fn startfile(path: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let (op, p) = (wide("open"), wide(path));
    let rc = unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), p.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    rc as isize > 32
}

/// The program Windows would use to open this file, if the extension has one.
fn associated_exe(path: &str) -> Option<String> {
    use windows_sys::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE};
    let ext = std::path::Path::new(path).extension()?.to_str()?;
    let assoc = wide(&format!(".{ext}"));
    let mut len = 0u32;
    unsafe {
        AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, assoc.as_ptr(), std::ptr::null(), std::ptr::null_mut(), &mut len);
    }
    if len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let hr = unsafe {
        AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, assoc.as_ptr(), std::ptr::null(), buf.as_mut_ptr(), &mut len)
    };
    if hr != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let exe = String::from_utf16_lossy(&buf[..end]);
    // Unassociated types resolve to OpenWith.exe, which is the "can't open this file" dialog, not an editor.
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(&exe);
    if exe.is_empty() || name.eq_ignore_ascii_case("openwith.exe") { None } else { Some(exe) }
}

fn notepad_path() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let notepad = crate::py::join(&root, &["System32", "notepad.exe"]);
    if crate::py::exists(&notepad) { notepad } else { "notepad.exe".into() }
}

fn open_with_notepad(path: &str) -> Result<(), String> {
    std::process::Command::new(notepad_path()).arg(path).spawn()
        .map(|_| ())
        .map_err(|e| format!("Can't open {path} in Notepad: {e}"))
}

/// Open a text file Reidcc edits: `$EDITOR` if set, else the default program, else Notepad.
/// `wait` is for a terminal editor launched from the TUI or CLI, which needs the console back.
pub fn open_text_file(path: &str, wait: bool) -> Result<(), String> {
    if !crate::py::exists(path) {
        return Err(format!("Can't find {path}."));
    }
    if let Some(editor) = std::env::var("EDITOR").ok().filter(|e| !e.is_empty()) {
        let mut cmd = std::process::Command::new(&editor);
        cmd.arg(path);
        let started = if wait { cmd.status().map(|_| ()) } else { cmd.spawn().map(|_| ()) };
        return started.map_err(|e| format!("Can't open {path} with {editor}: {e}"));
    }
    if associated_exe(path).is_some() && startfile(path) {
        return Ok(());
    }
    open_with_notepad(path)
}

/// End a process and everything under it, the way closing a Windows Terminal tab does. Used wherever
/// Reidcc has to take an engine down with its parent (SPEC-0.2.7 4.3: one copy, not three).
pub fn kill_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("taskkill").args(["/F", "/T", "/PID", &pid.to_string()])
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

#[cfg(test)]
mod holder_tests {
    use super::{associated_exe, file_holders, open_text_file};

    #[test]
    fn a_file_open_in_this_process_is_reported_by_restart_manager() {
        let path = std::env::temp_dir().join(format!("reid_holders_{}.txt", std::process::id()));
        let held = std::fs::File::create(&path).unwrap();
        let holders = file_holders(&path.to_string_lossy());
        assert!(holders.contains(&std::process::id()), "holders: {holders:?}");
        drop(held);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_missing_text_file_is_an_error_not_a_silent_open() {
        let path = std::env::temp_dir().join(format!("reid_missing_{}.md", std::process::id()));
        let err = open_text_file(&path.to_string_lossy(), false).unwrap_err();
        assert!(err.contains("Can't find"), "{err}");
    }

    #[test]
    fn txt_has_a_windows_open_handler() {
        let path = std::env::temp_dir().join("reid_assoc.txt");
        assert!(associated_exe(&path.to_string_lossy()).is_some());
    }

    #[test]
    fn openwith_is_not_treated_as_an_editor() {
        let path = std::env::temp_dir().join("reid_assoc.reidcc-no-open");
        if let Some(exe) = associated_exe(&path.to_string_lossy()) {
            let name = exe.rsplit(['\\', '/']).next().unwrap_or(&exe);
            assert!(!name.eq_ignore_ascii_case("openwith.exe"), "{exe}");
        }
    }
}
