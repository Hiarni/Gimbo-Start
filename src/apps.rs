//! What is installed: the shortcuts of both Start menu folders, plus the packaged apps from the
//! shell's app folder. Read on a worker thread, again whenever Windows reports a change.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::*;
use windows::core::{Interface, PCWSTR};

use crate::util;

/// PKEY_AppUserModel_ID
pub const PKEY_APP_ID: windows::Win32::Foundation::PROPERTYKEY = windows::Win32::Foundation::PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 5 };

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct App {
    /// path of the shortcut, or the app id of a packaged app
    pub target: String,
    pub name: String,
    /// `name` prepared for searching
    #[serde(skip)]
    pub key: String,
    /// folder in the Start menu ("" = top level)
    pub folder: String,
    /// Windows' app id, for the recent documents
    pub aumid: String,
    /// shortcuts of the same name in the same folder, which the list leaves out
    pub also: Vec<String>,
}

/// A packaged app is told from a path by its id "Family!App".
pub fn is_packaged(target: &str) -> bool {
    target.contains('!') && !target.contains('\\') && !target.contains(':')
}
/// What the shell parses: a path or shell:AppsFolder\id.
pub fn shell_name(target: &str) -> String {
    if is_packaged(target) { format!(r"shell:AppsFolder\{target}") } else { util::expand(target) }
}

pub fn item(name: &str) -> windows::core::Result<IShellItem> {
    let w = util::wide(name);
    unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }
}
pub fn display_name(i: &IShellItem) -> String {
    unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY).map(util::take_pwstr).unwrap_or_default() }
}
fn parsing_name(i: &IShellItem) -> String {
    unsafe { i.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(util::take_pwstr).unwrap_or_default() }
}

fn each(folder: &IShellItem, mut f: impl FnMut(IShellItem)) -> windows::core::Result<()> {
    unsafe {
        let e: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut got = [None];
            let mut n = 0;
            // at the end it answers with nothing, not with an error
            e.Next(&mut got, Some(&mut n))?;
            if n == 0 {
                return Ok(());
            }
            if let Some(i) = got[0].take() {
                f(i);
            }
        }
    }
}

pub fn menu_folders() -> Vec<PathBuf> {
    [FOLDERID_Programs, FOLDERID_CommonPrograms].iter().filter_map(util::known_folder).collect()
}

/// The same, there or not. None: Windows does not tell.
pub fn menu_folders_to_be() -> [Option<PathBuf>; 2] {
    [FOLDERID_Programs, FOLDERID_CommonPrograms].each_ref().map(util::folder_to_be)
}

/// An entry of the Start menu that is only a shortcut: nothing but this may be deleted.
pub fn is_link(path: &str) -> bool {
    link_in(path, &menu_folders())
}
pub fn link_in(path: &str, folders: &[PathBuf]) -> bool {
    let p = Path::new(path);
    let inside = |d: &PathBuf| {
        let d = format!("{}\\", d.to_string_lossy().trim_end_matches('\\')).to_lowercase();
        d.len() > 3 && path.to_lowercase().starts_with(&d)
    };
    p.extension().is_some_and(|x| ["lnk", "url", "appref-ms"].iter().any(|k| x.eq_ignore_ascii_case(k))) && !p.components().any(|c| c == std::path::Component::ParentDir) && folders.iter().any(inside)
}

/// Uninstallers, help pages and web links clutter the list; the search does not want them either.
pub fn clutter(name: &str, path: &str) -> bool {
    let n = util::fold(name);
    let p = path.to_ascii_lowercase();
    if p.ends_with(".ini") || p.ends_with(".txt") || p.ends_with(".html") || p.ends_with(".chm") || p.ends_with(".pdf") {
        return true;
    }
    ["uninstall", "deinstall", "entfernen", "remove "].iter().any(|w| n.starts_with(w)) || n.ends_with(" uninstall") || n.ends_with(" deinstallieren") || n.ends_with(" uninstaller")
}

/// A shortcut to a web page. Those of games lead to their launcher (steam://…) and are programs.
fn web_page(url_file: &str) -> bool {
    let b = std::fs::read(url_file).unwrap_or_default();
    let to = String::from_utf8_lossy(&b).lines().find_map(|l| l.trim().split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case("url")).map(|(_, v)| v.trim().to_ascii_lowercase()));
    to.is_none_or(|u| !u.contains(':') || ["http:", "https:", "file:", "mailto:"].iter().any(|p| u.starts_with(p)))
}

/// The Start menu folders, and whether all of them could be read. One that does not exist is empty; one
/// that is out of reach (on a server, right after signing in) is not.
fn walk_all(folders: &[Option<PathBuf>], out: &mut Vec<App>) -> bool {
    let mut all = true;
    for d in folders {
        let Some(d) = d else {
            all = false;
            continue;
        };
        if let Err(e) = walk(d, "", 0, out) {
            if e.kind() != std::io::ErrorKind::NotFound || crate::cfg::away(d) {
                util::log(&format!("start menu folder: {e}"));
                all = false;
            }
        }
    }
    all
}
/// Out of reach for now, unlike a folder that is gone or not for us.
pub fn passing(e: &std::io::Error, at: &Path) -> bool {
    use std::io::ErrorKind::*;
    match e.kind() {
        PermissionDenied => false,
        NotFound => crate::cfg::away(at),
        _ => true,
    }
}
/// Reads on after something that could not be read, and tells of it at the end.
fn walk(dir: &Path, folder: &str, depth: u32, out: &mut Vec<App>) -> std::io::Result<()> {
    let rd = std::fs::read_dir(dir)?;
    let mut lost = Ok(());
    for e in rd {
        let e = match e {
            Ok(e) => e,
            Err(e) => {
                lost = if passing(&e, dir) { Err(e) } else { lost };
                continue;
            }
        };
        let p = e.path();
        let s = p.to_string_lossy().into_owned();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            if depth < 4 {
                // the name Windows shows (translated by desktop.ini)
                let n = item(&s).map(|i| display_name(&i)).ok().filter(|n| !n.is_empty()).unwrap_or_else(|| e.file_name().to_string_lossy().into_owned());
                // folders inside folders lie flat in the outer one
                if let Err(e) = walk(&p, if folder.is_empty() { &n } else { folder }, depth + 1, out) {
                    if passing(&e, &p) {
                        lost = Err(e);
                    }
                }
            }
        } else if p.extension().is_some_and(|x| ["lnk", "url", "appref-ms", "exe"].iter().any(|k| x.eq_ignore_ascii_case(k))) {
            let name = item(&s).map(|i| display_name(&i)).unwrap_or_default();
            let name = name.trim_end_matches(".lnk").to_string();
            let web = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("url")) && web_page(&s);
            if !name.is_empty() && !web && !clutter(&name, &s) {
                out.push(App { key: util::fold(&name), name, target: s, folder: folder.into(), aumid: String::new(), also: Vec::new() });
            }
        }
    }
    lost
}

/// The programs, and whether that is all: right after signing in the shell may not be ready yet.
pub fn scan() -> (Vec<App>, bool) {
    let mut out = Vec::new();
    let read = walk_all(&menu_folders_to_be(), &mut out);
    // names → app id, and the packaged apps themselves
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut packaged = Vec::new();
    let r = item("shell:AppsFolder").and_then(|f| {
        each(&f, |i| {
            let (n, id) = (display_name(&i), parsing_name(&i));
            if n.is_empty() || id.is_empty() {
                return;
            }
            if is_packaged(&id) {
                packaged.push(App { key: util::fold(&n), name: n, target: id.clone(), folder: String::new(), aumid: id, also: Vec::new() });
            } else {
                ids.insert(n, id);
            }
        })
    });
    if let Err(e) = &r {
        util::log(&format!("app folder: {e}"));
    }
    for a in &mut out {
        if let Some(id) = ids.get(&a.name) {
            a.aumid = id.clone();
        }
    }
    // a packaged app with its own shortcut appears once
    let have: HashSet<String> = out.iter().map(|a| a.key.clone()).collect();
    out.extend(packaged.into_iter().filter(|a| !have.contains(&a.key)));
    tidy(&mut out);
    let whole = read && r.is_ok() && !out.is_empty();
    (out, whole)
}

fn kept_file() -> PathBuf {
    util::home_dir().join("apps.json")
}
/// The list of the last time: shown until the new one is read, which takes some seconds after signing in.
pub fn kept() -> Vec<App> {
    kept_in(&kept_file())
}
fn kept_in(p: &Path) -> Vec<App> {
    let mut v: Vec<App> = std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    v.retain(|a| !a.target.is_empty() && !a.name.is_empty());
    for a in &mut v {
        a.key = util::fold(&a.name);
    }
    v
}
pub fn keep(v: &[App]) {
    keep_in(&kept_file(), v);
}
fn keep_in(p: &Path, v: &[App]) {
    if let Ok(b) = serde_json::to_vec(v) {
        if std::fs::read(p).is_ok_and(|old| old == b) {
            return;
        }
        if let Err(e) = util::write_safe(p, &b) {
            util::log(&format!("apps.json not saved: {e}"));
        }
    }
}

/// Sorted by name; the same program from both Start menu folders appears once.
fn tidy(v: &mut Vec<App>) {
    v.sort_by(|a, b| a.key.cmp(&b.key).then_with(|| a.target.len().cmp(&b.target.len())));
    let mut one: Vec<App> = Vec::with_capacity(v.len());
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    for a in v.drain(..) {
        match at.entry((a.key.clone(), a.folder.clone())) {
            std::collections::hash_map::Entry::Occupied(e) => one[*e.get()].also.push(a.target),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(one.len());
                one.push(a);
            }
        }
    }
    *v = one;
    // alone in its folder: no folder needed, unless another program has the same name
    let mut count: HashMap<String, usize> = HashMap::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    for a in v.iter() {
        *count.entry(a.folder.clone()).or_default() += 1;
        *names.entry(a.key.clone()).or_default() += 1;
    }
    for a in v.iter_mut() {
        if !a.folder.is_empty() && count[&a.folder] == 1 && names[&a.key] == 1 {
            a.folder.clear();
        }
    }
}

/// Takes deleted shortcuts out. Where one of the same name is left, that takes its place: (old, new).
pub fn without(v: &mut Vec<App>, gone: &[String]) -> Vec<(String, String)> {
    let is = |t: &str| gone.iter().any(|g| g.eq_ignore_ascii_case(t));
    let mut moved = Vec::new();
    v.retain_mut(|a| {
        a.also.retain(|t| !is(t));
        if !is(&a.target) {
            return true;
        }
        if a.also.is_empty() {
            return false;
        }
        let new = a.also.remove(0);
        moved.push((std::mem::replace(&mut a.target, new.clone()), new));
        true
    });
    moved
}

/// Icons Windows' own Start menu has pinned as files, in the order they were pinned.
pub fn windows_pins() -> Vec<String> {
    let Some(d) = std::env::var_os("APPDATA").map(PathBuf::from) else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(d.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\StartMenu")) else { return Vec::new() };
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .filter_map(|e| Some((e.metadata().ok()?.created().ok()?, e.path())))
        .collect();
    v.sort();
    v.into_iter().map(|(_, p)| p.to_string_lossy().into_owned()).collect()
}

/// Where a shortcut leads; the path itself for anything else.
pub fn resolve(path: &str) -> Option<String> {
    leads(path).map(|l| l.0)
}
/// The same with what the shortcut tells the program.
pub fn leads(path: &str) -> Option<(String, String)> {
    if !path.to_ascii_lowercase().ends_with(".lnk") {
        return Some((path.to_string(), String::new()));
    }
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let f: IPersistFile = l.cast().ok()?;
        let w = util::wide(path);
        f.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?;
        let mut b = [0u16; 1024];
        l.GetPath(&mut b, std::ptr::null_mut(), 0).ok()?;
        let s = util::from_wide(&b);
        let mut b = [0u16; 2048];
        let _ = l.GetArguments(&mut b);
        (!s.is_empty()).then(|| (s, util::from_wide(&b).trim().to_string()))
    }
}

/// What a shortcut was made for is not at its place: does Windows know where it went? (As when it is
/// started, but without a question and without looking for something alike.)
pub fn follows(path: &str) -> bool {
    unsafe {
        let run = || -> windows::core::Result<bool> {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.cast::<IPersistFile>()?.Load(PCWSTR(util::wide(path).as_ptr()), STGM_READ)?;
            // the upper half: so many milliseconds
            l.Resolve(windows::Win32::Foundation::HWND::default(), (SLR_NO_UI.0 | SLR_NOUPDATE.0 | SLR_NOSEARCH.0) as u32 | 1500 << 16)?;
            let mut b = [0u16; 1024];
            l.GetPath(&mut b, std::ptr::null_mut(), 0)?;
            Ok(std::path::Path::new(&util::from_wide(&b)).exists())
        };
        run().unwrap_or(false)
    }
}

/// Documents opened last with an app, newest first.
pub fn recent(aumid: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if aumid.is_empty() {
        return out;
    }
    unsafe {
        let Ok(l) = CoCreateInstance::<_, IApplicationDocumentLists>(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER) else { return out };
        let w = util::wide(aumid);
        if l.SetAppID(PCWSTR(w.as_ptr())).is_err() {
            return out;
        }
        let Ok(a) = l.GetList::<IObjectArray>(ADLT_RECENT, 8) else { return out };
        for i in 0..a.GetCount().unwrap_or(0) {
            if let Ok(i) = a.GetAt::<IShellItem>(i) {
                let p = i.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).map(util::take_pwstr).unwrap_or_default();
                let n = display_name(&i);
                if !p.is_empty() && !n.is_empty() {
                    out.push((n, p));
                }
            }
        }
    }
    out
}

/// The app id written into a shortcut.
pub fn aumid_of(target: &str) -> String {
    if is_packaged(target) {
        return target.to_string();
    }
    unsafe {
        item(&shell_name(target))
            .and_then(|i| i.cast::<IShellItem2>())
            .and_then(|i| i.GetString(&PKEY_APP_ID))
            .map(util::take_pwstr)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn a(n: &str, f: &str, t: &str) -> App {
        App { target: t.into(), name: n.into(), key: util::fold(n), folder: f.into(), aumid: String::new(), also: Vec::new() }
    }
    #[test]
    fn a_second_shortcut_takes_the_place_of_a_deleted_one() {
        let app = |t: &str, d: &str| App { target: t.into(), name: "Foo".into(), key: "foo".into(), folder: d.into(), aumid: String::new(), also: Vec::new() };
        let mut v = vec![app("C:\\lang\\foo.lnk", ""), app("C:\\foo.lnk", ""), app("C:\\x\\foo.lnk", "X")];
        tidy(&mut v);
        let i = v.iter().position(|a| a.target == "C:\\foo.lnk").unwrap();
        assert!(v.len() == 2 && v[i].also == ["C:\\lang\\foo.lnk"]);
        let mut w = v.clone();
        assert_eq!(without(&mut w, &["c:\\FOO.lnk".into()]), [("C:\\foo.lnk".to_string(), "C:\\lang\\foo.lnk".to_string())]);
        assert!(w.len() == 2 && w[i].target == "C:\\lang\\foo.lnk" && w[i].also.is_empty());
        // both gone: so is the entry
        assert!(without(&mut v, &["C:\\foo.lnk".into(), "C:\\lang\\foo.lnk".into()]).is_empty() && v.len() == 1);
    }
    #[test]
    fn only_shortcuts_of_the_start_menu_can_be_deleted() {
        let d = [PathBuf::from(r"C:\Menu\Programs"), PathBuf::new()];
        for (p, yes) in [
            (r"c:\menu\PROGRAMS\Spiel\A.LNK", true),
            (r"C:\Menu\Programs\a.url", true),
            (r"C:\Menu\Programs\a.exe", false),
            (r"C:\Menu\Programs\Spiel", false),
            (r"C:\Menu\Programs2\a.lnk", false),
            (r"C:\Menu\Programs\..\..\a.lnk", false),
            (r"D:\a.lnk", false),
            ("demo!app", false),
            ("", false),
        ] {
            assert_eq!(link_in(p, &d), yes, "{p}");
        }
    }
    #[test]
    fn duplicates_and_lonely_folders() {
        let mut v = vec![a("Zed", "", "u\\Zed.lnk"), a("Alpha", "Alpha Suite", "c\\Alpha.lnk"), a("Zed", "", "common\\Zed.lnk"), a("B1", "B", "1"), a("B2", "B", "2")];
        tidy(&mut v);
        assert_eq!(v.iter().map(|a| (a.name.as_str(), a.folder.as_str())).collect::<Vec<_>>(), [("Alpha", ""), ("B1", "B"), ("B2", "B"), ("Zed", "")]);
    }
    #[test]
    fn the_same_name_keeps_its_folder() {
        let mut v = vec![a("Konfiguration", "Produkt A", "1"), a("Konfiguration", "Produkt B", "2")];
        tidy(&mut v);
        assert_eq!(v.iter().map(|a| a.folder.as_str()).collect::<Vec<_>>(), ["Produkt A", "Produkt B"]);
    }
    #[test]
    fn a_folder_out_of_reach_is_not_empty() {
        let d = std::env::temp_dir().join(format!("gimbo-start-menu-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let free = ('D'..='Z').rev().map(|c| format!("{c}:\\")).find(|p| !Path::new(p).exists()).unwrap();
        let mut out = Vec::new();
        // never made: empty
        assert!(walk_all(&[Some(d.clone()), Some(d.join("nie"))], &mut out));
        assert!(!walk_all(&[Some(d.clone()), Some(Path::new(&free).join("Start").join("Programs"))], &mut out));
        assert!(!walk_all(&[None, Some(d.clone())], &mut out));
        let _ = std::fs::remove_dir(&d);
    }
    #[test]
    fn what_cannot_be_read_for_now_makes_a_list_with_holes() {
        use std::io::{Error, ErrorKind};
        let here = std::env::temp_dir().join("nie");
        let of = |k: ErrorKind| passing(&Error::from(k), &here);
        assert_eq!((of(ErrorKind::PermissionDenied), of(ErrorKind::NotFound), of(ErrorKind::TimedOut), passing(&Error::from_raw_os_error(64), &here)), (false, false, true, true));
    }
    #[test]
    fn the_list_of_the_last_time() {
        let p = std::env::temp_dir().join(format!("gimbo-start-apps-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&p);
        assert!(kept_in(&p).is_empty());
        let v = vec![App { also: vec!["C:\\b.lnk".into()], aumid: "x".into(), ..a("Ärger", "Spiele", "C:\\a.lnk") }, a("Zed", "", "Fam!App")];
        keep_in(&p, &v);
        assert_eq!(kept_in(&p), v);
        // half of it, or something else: then there is none
        for b in [&std::fs::read(&p).unwrap()[..40], b"{}", b"[{\"name\":1}]"] {
            std::fs::write(&p, b).unwrap();
            assert!(kept_in(&p).is_empty());
        }
        std::fs::remove_file(&p).unwrap();
    }
    #[test]
    fn targets() {
        assert!(is_packaged("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
        assert!(!is_packaged(r"C:\Wow!\x.lnk"));
        assert!(clutter("Uninstall Foo", "x.lnk") && !clutter("Foo", "x.lnk"));
        assert!(!clutter("Uninstallator Pro", "x.exe") || clutter("Uninstall", "x.lnk"));
    }
    #[test]
    fn scans_this_pc() {
        std::thread::spawn(|| unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let (v, whole) = scan();
            assert!(whole);
            assert!(v.len() > 5);
            assert!(v.iter().any(|a| is_packaged(&a.target)));
        })
        .join()
        .unwrap();
    }
    #[test]
    fn games_are_no_web_pages() {
        let p = std::env::temp_dir().join(format!("gimbo-start-{}.url", std::process::id()));
        for (s, web) in [("[InternetShortcut]\r\nURL=steam://rungameid/730\r\n", false), ("[InternetShortcut]\r\nurl = https://x.org\r\n", true), ("[InternetShortcut]\r\nIconIndex=0\r\n", true)] {
            std::fs::write(&p, s).unwrap();
            assert_eq!(web_page(&p.to_string_lossy()), web, "{s}");
        }
        std::fs::remove_file(&p).unwrap();
    }
}
