//! Programs that are not there yet: Windows' own package manager is asked for the name typed.
//! Off unless switched on. winget looks into its own list, which it fetches now and then.

use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{search, util};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Pack {
    pub name: String,
    pub id: String,
}
#[derive(Default)]
pub struct Store {
    got: Arc<Mutex<(String, Vec<Pack>)>>,
    to: Option<Sender<String>>,
    /// the text it was asked for last; empty again when that failed
    asked: Arc<Mutex<String>>,
}

/// Whoever types on is not asked for.
const PAUSE: Duration = Duration::from_millis(500);
/// Now and then it fetches its list first, which takes a while on a slow line.
const LONGEST: Duration = Duration::from_secs(90);

pub fn path() -> String {
    util::expand(r"%LOCALAPPDATA%\Microsoft\WindowsApps\winget.exe")
}
pub fn there() -> bool {
    // a link of its own kind, which cannot be followed like a file
    std::fs::symlink_metadata(path()).is_ok()
}

impl Store {
    /// What is known for this text.
    pub fn found(&self, text: &str) -> Vec<Pack> {
        let g = self.got.lock().unwrap();
        if g.0 == text.trim() { g.1.clone() } else { Vec::new() }
    }
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub fn put(&mut self, text: &str, v: Vec<Pack>) {
        *self.got.lock().unwrap() = (text.into(), v);
    }
    /// Asks for this text; an empty one stops a search under way.
    pub fn ask(&mut self, text: &str, h: isize, msg: u32) {
        let t = text.trim();
        // one that begins like an option would be taken for one
        let t = if t.starts_with(['-', '/']) || t.len() > 60 || t.chars().any(char::is_control) { "" } else { t };
        if t == *self.asked.lock().unwrap() || t.is_empty() && self.to.is_none() {
            return;
        }
        *self.asked.lock().unwrap() = t.into();
        let (got, asked) = (self.got.clone(), self.asked.clone());
        let to = self.to.get_or_insert_with(|| {
            let (a, b) = channel();
            util::spawn_com("winget", move || work(b, got, asked, h, msg));
            a
        });
        let _ = to.send(t.into());
    }
}

fn work(r: Receiver<String>, got: Arc<Mutex<(String, Vec<Pack>)>>, asked: Arc<Mutex<String>>, h: isize, msg: u32) {
    let Ok(mut text) = r.recv() else { return };
    'next: loop {
        // the last text counts, once it is quiet
        loop {
            let n = if text.is_empty() { r.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { r.recv_timeout(PAUSE) };
            match n {
                Ok(t) => text = t,
                Err(RecvTimeoutError::Timeout) => break,
                Err(_) => return,
            }
        }
        if got.lock().unwrap().0 != text {
            // asked again when it did not work out
            let failed = |t: &str| {
                let mut a = asked.lock().unwrap();
                if *a == t {
                    a.clear();
                }
            };
            let Some(mut c) = start(&text) else {
                failed(&text);
                text.clear();
                continue;
            };
            let t = Instant::now();
            // it is let finish whatever is typed meanwhile: stopped while fetching its list, it
            // would begin again every time
            let mut newer = None;
            let end = loop {
                match c.try_wait() {
                    Ok(Some(s)) => break s.code(),
                    Ok(None) if t.elapsed() < LONGEST => {}
                    _ => {
                        util::log("winget: no answer");
                        let _ = c.kill();
                        let _ = c.wait();
                        failed(&text);
                        text = newer.unwrap_or_default();
                        continue 'next;
                    }
                }
                match r.recv_timeout(Duration::from_millis(40)) {
                    Ok(n) => newer = Some(n),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
            };
            if let Some(n) = newer.filter(|n| *n != text) {
                text = n;
                continue;
            }
            // offline without a list, say: that is not "there is none"
            if !answered(end) {
                util::log(&format!("winget: {:08X}", end.unwrap_or_default()));
                failed(&text);
                text.clear();
                continue;
            }
            let mut b = Vec::new();
            if let Some(o) = &mut c.stdout {
                let _ = std::io::Read::read_to_end(&mut std::io::Read::take(o, 100_000), &mut b);
            }
            *got.lock().unwrap() = (text.clone(), read(&String::from_utf8_lossy(&b), &text));
            crate::app::post(h, msg, 0);
        }
        text.clear();
    }
}
/// Found some, or no program of that name.
fn answered(code: Option<i32>) -> bool {
    matches!(code.map(|c| c as u32), Some(0 | 0x8A15_0014))
}
fn start(text: &str) -> Option<Child> {
    // only the list winget brings: the Store would be asked over the internet for every text
    Command::new(path())
        .args(["search", "--query", text, "--source", "winget", "--count", "12", "--disable-interactivity"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|e| util::log(&format!("winget: {e}")))
        .ok()
}
/// An id goes into a command line: nothing but what ids are made of.
fn sound(id: &str) -> bool {
    id.len() < 128 && id.contains('.') && id.starts_with(|c: char| c.is_ascii_alphanumeric()) && id.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// A line by its places on the screen: a wide letter takes two.
fn places(l: &str) -> Vec<char> {
    let wide = |c: char| matches!(c as u32, 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD);
    l.chars().flat_map(|c| [Some(c), wide(c).then_some('\0')]).flatten().collect()
}
/// The table winget writes. Its words are in the language of Windows, the order is not.
fn read(s: &str, text: &str) -> Vec<Pack> {
    let q = util::fold(text);
    let l: Vec<&str> = s.lines().map(|l| l.rsplit('\r').find(|p| !p.trim().is_empty()).unwrap_or("")).collect();
    let Some(i) = l.iter().position(|l| l.len() > 20 && l.chars().all(|c| c == '-')).filter(|i| *i > 0) else { return Vec::new() };
    let head = places(l[i - 1]);
    // where the second column begins
    let Some(at) = (1..head.len()).find(|k| head[k - 1] == ' ' && head[*k] != ' ') else { return Vec::new() };
    let mut v: Vec<Pack> = Vec::new();
    for l in &l[i + 1..] {
        let c = places(l);
        // not in its column: left out rather than misread
        if c.len() <= at || c[at - 1] != ' ' {
            continue;
        }
        let name = c[..at].iter().filter(|c| **c != '\0').collect::<String>().trim().to_string();
        let id: String = c[at..].iter().take_while(|c| **c != ' ').collect();
        let meant = search::score(&q, &util::fold(&name)).or_else(|| search::score(&q, &util::fold(&id))).is_some();
        if sound(&id) && !name.is_empty() && meant && !v.iter().any(|p| p.id == id) {
            v.push(Pack { name, id });
        }
    }
    v.truncate(3);
    v
}
/// The command line that installs it, in a window where one sees what happens.
pub fn install(id: &str) -> String {
    format!("install --id {id} --exact --source winget --wait")
}

#[cfg(test)]
mod tests {
    use super::*;
    // (winget counts the places on the screen: a wide letter takes two)
    const T: &str = "   - \r   \\ \r\rName                   ID                          Version         Übereinstimmung\r\n---------------------------------------------------------------------------------\r\nAudacity               Audacity.Audacity           4.0.2.263060742 \r\nAudacium               SartoxOnlyGNU.Audacium      1.0.0           Tag: audacity\r\nAudacity über alles    A.B                         1\r\nAudacity böse          A.B&calc                    1\r\nAudacity gekürzt       Aud.Lang…                   1\r\n音声音声 audacity      C.D                         1\r\n<zusätzliche Einträge>\r\n";
    #[test]
    fn the_table() {
        let p = |n: &str, i: &str| Pack { name: n.into(), id: i.into() };
        assert_eq!(read(T, "Audacity"), [p("Audacity", "Audacity.Audacity"), p("Audacity über alles", "A.B"), p("音声音声 audacity", "C.D")]);
        let j = "名前       ID          バージョン\r\n------------------------------\r\nAudacity   A.C         1\r\n音声 au    A.D         1\r\n";
        assert_eq!(read(j, "au"), [p("Audacity", "A.C"), p("音声 au", "A.D")]);
        for s in ["", "Es wurde kein Paket gefunden.", "-------------------------------\r\nx", "Name\n------------------------------\nAudacity"] {
            assert!(read(s, "audacity").is_empty(), "{s}");
        }
        assert!(sound("Notepad++.Notepad++") && sound("7zip.7zip"));
        for s in ["", "abc", ".a", "-a.b", "a.b c", "a.b\"", "a.b;c", "a.b|c", "ä.b"] {
            assert!(!sound(s), "{s}");
        }
        assert_eq!(install("7zip.7zip"), "install --id 7zip.7zip --exact --source winget --wait");
    }
    #[test]
    fn only_a_sound_text_is_asked() {
        let mut s = Store::default();
        for t in ["", "--help", "/x", "a\nb", &"x".repeat(61)] {
            s.ask(t, 0, 0);
            assert!(s.to.is_none());
        }
        s.put("abc", vec![Pack::default()]);
        assert!(s.found(" abc ").len() == 1 && s.found("abcd").is_empty());
    }
    #[test]
    fn a_failure_is_no_answer() {
        assert!(answered(Some(0)) && answered(Some(0x8A15_0014u32 as i32)));
        assert!(!answered(Some(0x8A15_000Fu32 as i32)) && !answered(None));
    }
}
