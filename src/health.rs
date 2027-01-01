//! The check in the settings: does everything that leans on Windows really work? It looks only when
//! asked to, on a thread of its own.

use std::path::Path;
use std::time::Duration;

use crate::app::{Act, App};
use crate::cfg::{Config, Glass};
use crate::launch::Go;
use crate::settings::{Auto, Do};
use crate::util::{self, tr};
use crate::{apps, hook, taskbar};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Good,
    /// switched off by choice
    Off,
    Bad,
}
#[derive(Clone, PartialEq, Debug)]
pub enum Check {
    Key(Key),
    /// taskbars that should have our button, and those that do; None: switched off
    Button(Option<(usize, usize)>),
    /// starts with Windows, and is the task there that makes it quick?
    Start(Auto, bool),
    Saves(Saves),
    /// how many, and has the list been read since the start?
    Programs(usize, bool),
    /// what is pinned or in a side bar and leads nowhere
    Pins(Vec<String>),
    /// folders of the search that are gone; None: no files are looked for
    Folders(Option<Vec<String>>),
    Explorer(Entry),
    /// see-through is wanted, and does Windows show it?
    Glass(bool, bool),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Off,
    Good,
    /// Windows had dropped the hook; it is back
    Renewed,
    Deaf,
    /// another program has taken the key for itself: over programs with more rights it is heard no more
    Taken,
}
#[derive(Clone, PartialEq, Debug)]
pub enum Saves {
    Good,
    /// could not be read at the start, so nothing is written over them
    Locked,
    Failed(String),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Entry {
    On,
    Off,
    /// leads to another copy of the program
    Elsewhere,
}

/// What the app knows, taken along to the other thread.
struct Ask {
    cfg: Config,
    locked: bool,
    programs: usize,
    listed: bool,
}
impl Ask {
    fn look(self) -> Vec<Check> {
        let c = &self.cfg;
        let key = if !c.win_key {
            Key::Off
        } else if hook::hears() {
            if hook::free() { Key::Good } else { Key::Taken }
        } else {
            hook::renew();
            std::thread::sleep(Duration::from_millis(150));
            if hook::hears() { Key::Renewed } else { Key::Deaf }
        };
        let main = |h: isize| taskbar::class(windows::Win32::Foundation::HWND(h as *mut _)) == "Shell_TrayWnd";
        let bars = taskbar::trays().into_iter().filter(|t| c.button_all || main(t.0 as isize)).count();
        // (ours, not those of Windows that were found)
        let have = taskbar::with_button().into_iter().filter(|t| c.button_all || main(*t)).count();
        let auto = crate::settings::autostart_how();
        let mut v = vec![
            Check::Key(key),
            Check::Button(c.button.then_some((bars, have))),
            Check::Start(auto, auto == Auto::On && crate::early::there()),
            Check::Saves(if self.locked { Saves::Locked } else { saves(&util::home_dir()) }),
            Check::Programs(self.programs, self.listed),
            Check::Pins(targets(c).into_iter().filter(|t| gone(t)).collect()),
            Check::Folders(c.find_files.then(|| c.folders.iter().filter(|d| lost(d)).cloned().collect())),
            Check::Explorer(crate::shellmenu::state()),
        ];
        if c.glass != Glass::Solid {
            v.push(Check::Glass(true, crate::ui::glass_now(c.glass) != Glass::Solid));
        }
        v
    }
}
fn saves(dir: &Path) -> Saves {
    let p = dir.join("check.txt");
    let r = util::write_safe(&p, b"ok").and_then(|()| std::fs::read(&p)).map(|b| b == b"ok");
    let _ = std::fs::remove_file(&p);
    match r {
        Ok(true) => Saves::Good,
        Ok(false) => Saves::Failed(String::new()),
        Err(e) => Saves::Failed(e.to_string()),
    }
}
/// Everything pinned or in a side bar, once.
fn targets(c: &Config) -> Vec<String> {
    let mut v: Vec<String> = c.all_pins().map(|p| p.target.clone()).chain(c.all_sides().map(|s| s.target.clone())).collect();
    let mut seen = std::collections::HashSet::new();
    v.retain(|t| seen.insert(t.to_lowercase()));
    v
}
/// A folder or file on this PC that is no longer there. Not one on a drive that is not connected, and
/// none on another computer: asking there may take long.
fn lost(p: &str) -> bool {
    let q = Path::new(p);
    q.is_absolute() && !util::is_remote(p) && matches!(q.try_exists(), Ok(false)) && !crate::cfg::away(q)
}
/// Does it lead nowhere? A shortcut that is left of a program does too.
fn gone(t: &str) -> bool {
    if apps::is_packaged(t) {
        return apps::item(&apps::shell_name(t)).is_err();
    }
    if crate::known::find(t).is_some() || !Path::new(t).is_absolute() {
        return false;
    }
    // (one on another computer is not even opened)
    lost(t) || !util::is_remote(t) && t.to_lowercase().ends_with(".lnk") && apps::resolve(t).is_some_and(|to| to != t && lost(&to))
}

pub struct Line {
    pub state: State,
    pub title: &'static str,
    pub sub: String,
    pub mend: Option<(&'static str, Act)>,
}
impl App {
    /// Starts the check; `after`: what was just changed needs a moment.
    pub fn examine(&mut self, after: u64) {
        self.set.checking = true;
        self.repaint_set();
        self.look_over(after);
    }
    /// Something it told about may have changed: once more, without a word until it is known.
    pub fn examine_again(&mut self, after: u64) {
        if self.set.checks.is_some() && !self.set.h.is_invalid() {
            self.look_over(after);
        }
    }
    /// What of the settings the check talks about.
    pub fn check_key(&self) -> String {
        let c = &self.cfg;
        format!("{:?}", (c.win_key, c.button, c.button_all, c.glass, c.find_files, &c.folders, targets(c)))
    }
    fn look_over(&mut self, after: u64) {
        self.set.asked += 1;
        self.set.checked = self.check_key();
        if self.demo {
            return;
        }
        let turn = self.set.asked;
        let ask = Ask { cfg: self.cfg.clone(), locked: self.locked, programs: self.apps.len(), listed: self.listed };
        let (slot, h) = (self.got_checks.clone(), self.main.0 as isize);
        util::spawn_com("check", move || {
            std::thread::sleep(Duration::from_millis(after));
            let v = ask.look();
            *slot.lock().unwrap() = Some((turn, v));
            crate::app::post(h, crate::app::WM_CHECKS, 0);
        });
    }
    pub fn checks_came(&mut self) {
        // (only the last one asked for counts, and its answer is on the way)
        let got = self.got_checks.lock().unwrap().take();
        if let Some((_, v)) = got.filter(|g| g.0 == self.set.asked) {
            self.set.checks = Some(v);
            self.set.checking = false;
            self.repaint_set();
        }
    }
    pub fn check_line(&self, c: &Check) -> Line {
        use State::*;
        let set = |f: fn(&mut Config)| Act::set(f);
        let some = |v: &[String], name: &dyn Fn(&str) -> String| {
            let n: Vec<String> = v.iter().take(4).map(|t| name(t)).collect();
            format!("{}{}", n.join(", "), if v.len() > 4 { format!(" {} {}", tr("und weitere:", "and more:"), v.len() - 4) } else { String::new() })
        };
        let (title, (state, sub, mend)): (_, (State, String, Option<(&'static str, Act)>)) = match c {
            Check::Key(k) => (tr("Windows-Taste", "Windows key"), match k {
                Key::Off => (Off, tr("Abgeschaltet: Sie öffnet das Startmenü von Windows", "Switched off: it opens the Start menu of Windows").into(), Some((tr("Einschalten", "Switch on"), set(|c| c.win_key = true)))),
                Key::Good => (Good, tr("Kommt bei Gimbo Start an", "Gets to Gimbo Start").into(), None),
                Key::Renewed => (Good, tr("Windows hatte sie abgehängt, jetzt kommt sie wieder an", "Windows had cut it off, now it gets through again").into(), None),
                Key::Deaf => (Bad, tr("Kommt nicht an. Ein anderes Programm hält Tasten zurück, oft eines für Kürzel oder Spiele.", "Does not get through. Another program keeps keys to itself, often one for shortcuts or games.").into(), None),
                Key::Taken => (Bad, tr("Kommt an. Über Programmen mit Administratorrechten nicht, ein anderes Programm hat sie dort belegt.", "Gets through. Not over programs with administrator rights, another program has taken it there.").into(), None),
            }),
            Check::Button(b) => (tr("Startknopf", "Start button"), match b {
                None => (Off, tr("Abgeschaltet: Dort steht der von Windows", "Switched off: the one of Windows is there").into(), Some((tr("Einschalten", "Switch on"), set(|c| c.button = true)))),
                Some((0, _)) => (Bad, tr("Windows zeigt gerade keine Taskleiste", "Windows shows no taskbar at the moment").into(), None),
                Some((w, h)) if h >= w => (Good, if *w == 1 { tr("Steht auf der Taskleiste", "Is on the taskbar").into() } else { format!("{} {w} {}", tr("Steht auf allen", "Is on all"), tr("Taskleisten", "taskbars")) }, None),
                Some((w, h)) => (Bad, format!("{} {h} {} {w} {}", tr("Steht auf", "Is on"), tr("von", "of"), tr("Taskleisten", "taskbars")), Some((tr("Neu suchen", "Look again"), Act::Do(Do::FindBars)))),
            }),
            Check::Start(a, quick) => {
                let on = Some((tr("Einschalten", "Switch on"), Act::Do(Do::Autostart(true))));
                (tr("Start mit Windows", "Start with Windows"), match a {
                    Auto::On if *quick => (Good, tr("Gleich nach dem Anmelden", "Right after signing in").into(), None),
                    Auto::On => (Good, tr("Mit den anderen Programmen, etwas später", "With the other programs, a little later").into(), None),
                    Auto::Off => (Off, tr("Abgeschaltet", "Switched off").into(), on),
                    Auto::Denied => (Off, tr("Im Task-Manager von Windows abgeschaltet", "Switched off in the Task Manager of Windows").into(), on),
                    Auto::Elsewhere => (Bad, tr("Windows startet ein Gimbo Start aus einem anderen Ordner", "Windows starts a Gimbo Start from another folder").into(), Some((tr("Dieses nehmen", "Take this one"), Act::Do(Do::Autostart(true))))),
                })
            }
            Check::Saves(s) => (tr("Einstellungen", "Settings"), match s {
                Saves::Good => (Good, tr("Lassen sich speichern", "Can be saved").into(), None),
                Saves::Locked => (Bad, tr("Waren beim Start nicht lesbar, deshalb wird nichts überschrieben. Ein Neustart von Gimbo Start liest sie neu.", "Could not be read at the start, so nothing is written over them. Starting Gimbo Start again reads them anew.").into(), Some((tr("Ordner öffnen", "Open folder"), Act::Do(Do::OpenHome)))),
                Saves::Failed(e) => (Bad, format!("{} {e}", tr("Lassen sich nicht speichern.", "Cannot be saved.")), Some((tr("Ordner öffnen", "Open folder"), Act::Do(Do::OpenHome)))),
            }),
            Check::Programs(n, listed) => (tr("Programme", "Programs"), match (n, listed) {
                (0, true) => (Bad, tr("Windows nennt keine Programme", "Windows names no programs").into(), None),
                (_, true) => (Good, format!("{n} {}", tr("gefunden", "found")), None),
                _ => (Good, tr("Die Liste wird gerade gelesen", "The list is being read").into(), None),
            }),
            Check::Pins(v) if v.is_empty() => (tr("Anheftungen", "Pins"), (Good, tr("Alle führen zu etwas", "All of them lead somewhere").into(), None)),
            Check::Pins(v) => {
                let w = v.clone();
                let sub = format!("{} {}. {}", tr("Nicht mehr da:", "No longer there:"), some(v, &|t| self.any_name(t)), tr("Im Menü lässt es sich rückgängig machen.", "It can be undone in the menu."));
                (tr("Anheftungen", "Pins"), (Bad, sub, Some((tr("Entfernen", "Remove"), Act::set(move |c| c.forget(&w))))))
            }
            Check::Folders(f) => (tr("Ordner der Suche", "Folders of the search"), match f {
                None => (Off, tr("Die Suche nach Dateien ist abgeschaltet", "Searching for files is switched off").into(), None),
                Some(v) if v.is_empty() => (Good, tr("Alle da", "All there").into(), None),
                Some(v) => {
                    let w = v.clone();
                    (Bad, format!("{} {}", tr("Nicht mehr da:", "No longer there:"), some(v, &|t| t.into())), Some((tr("Entfernen", "Remove"), Act::set(move |c| c.folders.retain(|d| !w.contains(d))))))
                }
            }),
            Check::Explorer(e) => (tr("Eintrag im Explorer", "Entry in the Explorer"), match e {
                Entry::On => (Good, tr("„An Gimbo Start anheften“ ist da", "“Pin to Gimbo Start” is there").into(), None),
                Entry::Off => (Off, tr("Abgeschaltet", "Switched off").into(), Some((tr("Einschalten", "Switch on"), Act::Do(Do::ShellMenu(true))))),
                Entry::Elsewhere => (Bad, tr("Führt zu einem Gimbo Start in einem anderen Ordner", "Leads to a Gimbo Start in another folder").into(), Some((tr("Dieses nehmen", "Take this one"), Act::Do(Do::ShellMenu(true))))),
            }),
            Check::Glass(_, true) => (tr("Durchsichtige Flächen", "See-through surfaces"), (Good, tr("Windows zeigt sie", "Windows shows them").into(), None)),
            Check::Glass(_, false) => (tr("Durchsichtige Flächen", "See-through surfaces"), (Off, tr("In Windows abgeschaltet oder wegen Energiesparen aus, das Menü ist deshalb einfarbig", "Switched off in Windows or off to save energy, so the menu has a plain colour").into(), Some((tr("Windows-Einstellung", "Windows setting"), Act::Go(Go::Run("ms-settings:colors".into(), String::new())))))),
        };
        Line { state, title, sub, mend }
    }
    fn any_name(&self, t: &str) -> String {
        self.cfg.all_pins().find(|p| p.target == t && !p.name.is_empty()).map(|p| p.name.clone()).unwrap_or_else(|| self.app_name(t))
    }
    /// What the check says as a whole.
    pub fn check_sum(&self) -> String {
        let Some(v) = self.set.checks.as_ref().filter(|_| !self.set.checking) else {
            return if self.set.checking { tr("Einen Moment …", "One moment …") } else { tr("Prüft Windows-Taste, Startknopf, Start mit Windows und mehr. Was nicht stimmt, lässt sich oft gleich beheben.", "Checks the Windows key, the start button, starting with Windows and more. What is wrong can often be fixed at once.") }.into();
        };
        match v.iter().filter(|c| self.check_line(c).state == State::Bad).count() {
            0 => tr("Alles in Ordnung", "All is well").into(),
            1 => tr("Ein Punkt stimmt nicht", "One thing is wrong").into(),
            n => format!("{n} {}", tr("Punkte stimmen nicht", "things are wrong")),
        }
    }
}

#[cfg(test)]
pub fn every() -> Vec<Check> {
    let long = || (0..6).map(|i| format!(r"C:\Ein ziemlich langer Ordner\Noch einer {i}\Programm mit langem Namen {i}.exe")).collect::<Vec<_>>();
    let mut v: Vec<Check> = [Key::Off, Key::Good, Key::Renewed, Key::Deaf, Key::Taken].map(Check::Key).into();
    v.extend([None, Some((0, 0)), Some((1, 1)), Some((3, 3)), Some((3, 1))].map(Check::Button));
    v.extend([(Auto::On, true), (Auto::On, false), (Auto::Off, false), (Auto::Denied, false), (Auto::Elsewhere, false)].map(|a| Check::Start(a.0, a.1)));
    v.extend([Saves::Good, Saves::Locked, Saves::Failed("Zugriff verweigert (os error 5)".into())].map(Check::Saves));
    v.extend([Check::Programs(0, true), Check::Programs(300, true), Check::Programs(0, false), Check::Pins(Vec::new()), Check::Pins(long()), Check::Folders(None), Check::Folders(Some(Vec::new())), Check::Folders(Some(long()))]);
    v.extend([Entry::On, Entry::Off, Entry::Elsewhere].map(Check::Explorer));
    v.extend([Check::Glass(true, true), Check::Glass(true, false)]);
    v
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_leads_nowhere() {
        let dir = std::env::temp_dir().join(format!("gimbo-health-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("da.exe");
        std::fs::write(&f, b"x").unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        assert!(!gone(&p("da.exe")) && gone(&p("weg.exe")) && gone(&p("weg.lnk")) && !gone(&dir.to_string_lossy()));
        // a drive that is not there, another computer, a place of Windows, an address, a command
        let free = ('D'..='Z').rev().map(|c| format!(r"{c}:\")).find(|d| !Path::new(d).exists()).unwrap();
        for t in [format!("{free}x.exe"), r"\\niemand\x\y.exe".into(), "known:documents".into(), "https://example.org".into(), "cmd".into(), "-".into()] {
            assert!(!gone(&t), "{t}");
        }
        assert!(gone("Gibt.Es.Nicht_123!App"));
        // a real one is there: the settings of Windows, and what else is installed
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED).unwrap() };
        assert!(!gone("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"));
        let real = apps::scan();
        assert!(!real.0.is_empty());
        for a in real.0.iter().filter(|a| apps::is_packaged(&a.target)).take(3) {
            assert!(!gone(&a.target), "{}", a.target);
        }
        let now = std::time::Instant::now();
        assert!(!gone(r"\\niemand\x\y.lnk") && now.elapsed() < Duration::from_millis(300));
        assert_eq!(saves(&dir), Saves::Good);
        assert!(!dir.join("check.txt").exists());
        // a file where the folder should be
        assert!(matches!(saves(&f), Saves::Failed(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
