//! Gimbo Start: a lean start menu for Windows 11.
#![windows_subsystem = "windows"]

mod app;
mod apps;
mod cfg;
mod designs;
mod early;
mod gfx;
mod health;
mod hook;
mod icons;
mod keys;
mod known;
mod later;
mod launch;
mod looks;
mod menu;
mod net;
mod opened;
#[cfg(test)]
mod overlap;
mod peek;
mod pictures;
mod player;
mod popup;
mod say;
mod scene;
mod search;
mod settings;
mod shellmenu;
mod signs;
mod symbol;
mod taskbar;
mod ui;
mod update;
mod user;
mod util;
mod widgets;
mod winget;

use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const HELP: &str = "GimboStart.exe [--toggle | --settings | --quit | --pin <path> | --check | --bilder <folder> <icons>]\n";

/// Text for whoever started us from a console.
fn say(s: &str) {
    use std::io::Write;
    unsafe {
        let _ = windows::Win32::System::Console::AttachConsole(windows::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
    let _ = std::io::stdout().write_all(s.as_bytes());
}

fn main() {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let has = |n: &str| args.iter().any(|a| a == n);
    let after = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1));
    if has("--help") || has("-h") {
        return say(HELP);
    }
    if has("--check") {
        return say(&taskbar::report());
    }
    if let Some(d) = after("--bilder") {
        let mut rest = args.iter().skip_while(|a| *a != d).skip(1);
        let (icons, only) = (rest.next().cloned().unwrap_or_default(), rest.next().cloned().unwrap_or_default());
        if let Err(e) = pictures::run(std::path::Path::new(d), std::path::Path::new(&icons), &only) {
            say(&format!("{e}\n"));
            std::process::exit(1);
        }
        return;
    }
    // started by Windows the current folder is System32, by hand the one with the program
    if let Some(d) = std::env::var_os("USERPROFILE") {
        let _ = std::env::set_current_dir(d);
    }
    std::panic::set_hook(Box::new(|i| util::log(&format!("crash: {i}"))));
    if has(early::ARG) {
        return early::run();
    }
    if has("--forget-autostart") {
        return early::forget();
    }
    let cmd = if has("--quit") { 3 } else if has("--toggle") { 1 } else { 2 };

    // the old version makes room for the new one
    if let Some(pid) = after("--updated").and_then(|p| p.parse::<u32>().ok()) {
        unsafe {
            if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(p, 10_000);
                let _ = CloseHandle(p);
            }
        }
    }
    if cmd == 3 {
        early::leave();
        // the setup ends it too, but starts it again itself
        if !has("--setup") {
            early::ended();
        }
    }
    if has("--autostart") && !early::wait() {
        return;
    }
    unsafe {
        // one per user session; a second home folder (tests) counts as another program
        let name = match std::env::var_os("GIMBO_START_HOME") {
            Some(_) => w!("Local\\GimboStart-test"),
            None => w!("Local\\GimboStart"),
        };
        let m = CreateMutexW(None, false, name);
        // Taken without a window: a copy that just starts or ends, or one that pins something. The
        // Explorer starts one per file chosen, all at the same moment
        let mut first = false;
        let mut other = None;
        for i in 0..100 {
            first = m.as_ref().is_ok_and(|m| WaitForSingleObject(*m, if i == 0 { 0 } else { 100 }) != WAIT_TIMEOUT);
            other = if first { None } else { FindWindowW(app::CLASS, None).ok() };
            if first || other.is_some() || m.is_err() {
                break;
            }
        }
        if let Some(p) = after("--pin") {
            let done = match other {
                Some(h) => shellmenu::send(h, p),
                None => first && shellmenu::write(p),
            };
            // the next one of several files goes on meanwhile
            let turn = m.ok().filter(|_| first);
            if let Some(m) = turn {
                let _ = ReleaseMutex(m);
            }
            if !done {
                shellmenu::failed(turn);
            }
            return;
        }
        if !first {
            if let Some(h) = other.filter(|_| !has("--autostart")) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(h), app::WM_CMD, WPARAM(cmd), LPARAM(0));
            }
            return;
        }
        if cmd == 3 {
            return;
        }
        if !has("--autostart") {
            early::wanted();
        } else if early::was_ended() {
            return;
        }
        // after a crash Windows starts it again (only if it had run for a minute)
        let _ = windows::Win32::System::Recovery::RegisterApplicationRestart(PCWSTR(util::wide("--autostart").as_ptr()), windows::Win32::System::Recovery::RESTART_NO_REBOOT);
        if let Err(e) = app::run(if has("--toggle") { 1 } else { 0 }, has("--settings")) {
            util::log(&format!("ended: {e}"));
        }
        if let Ok(m) = m {
            let _ = ReleaseMutex(m);
        }
    }
}
