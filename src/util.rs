//! Small helpers: text, folders, registry, log, files that survive a crash.

use std::io::Write;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{KF_FLAG_DONT_VERIFY, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
use windows::core::{GUID, PCWSTR, PWSTR};

#[cfg(not(test))]
static GERMAN: AtomicBool = AtomicBool::new(true);
// tests run side by side, each with its own language
#[cfg(test)]
thread_local! {
    static GERMAN: AtomicBool = const { AtomicBool::new(true) };
}

#[cfg(not(test))]
pub fn set_german(on: bool) {
    GERMAN.store(on, Ordering::Relaxed);
}
#[cfg(not(test))]
pub fn german() -> bool {
    GERMAN.load(Ordering::Relaxed)
}
#[cfg(test)]
pub fn set_german(on: bool) {
    GERMAN.with(|g| g.store(on, Ordering::Relaxed));
}
#[cfg(test)]
pub fn german() -> bool {
    GERMAN.with(|g| g.load(Ordering::Relaxed))
}
/// The text in the language shown.
pub fn tr(de: &'static str, en: &'static str) -> &'static str {
    if german() { de } else { en }
}
pub fn windows_is_german() -> bool {
    // the tests as on an English Windows
    #[cfg(test)]
    if std::env::var_os("GIMBO_START_ENGLISH").is_some() {
        return false;
    }
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3FF == 0x07 }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
pub fn wide_os(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}
/// Text up to the first zero.
pub fn from_wide(b: &[u16]) -> String {
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..n])
}
/// Takes over a string the shell allocated.
pub fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    folder(id, KNOWN_FOLDER_FLAG(0))
}
/// The same, there or not.
pub fn folder_to_be(id: &GUID) -> Option<PathBuf> {
    folder(id, KF_FLAG_DONT_VERIFY)
}
fn folder(id: &GUID, flag: KNOWN_FOLDER_FLAG) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, flag, None).ok()?;
        let s = std::ffi::OsString::from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const _));
        Some(s.into())
    }
}

/// On another computer: asking may take many seconds when that one is off.
pub fn is_remote(p: &str) -> bool {
    let b = p.as_bytes();
    if p.starts_with(r"\\") {
        return !p.starts_with(r"\\?\") && !p.starts_with(r"\\.\");
    }
    b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() && unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(windows::core::PCWSTR(wide(&format!("{}:\\", b[0] as char)).as_ptr())) } == 4
}
/// Lies in the cloud only: reading it would download it first.
pub fn is_away(m: &std::fs::Metadata) -> bool {
    // OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS
    std::os::windows::fs::MetadataExt::file_attributes(m) & (0x1000 | 0x40000 | 0x400000) != 0
}
/// Is it a folder? For the network the name decides, so no window waits.
pub fn is_dir(p: &std::path::Path) -> bool {
    if is_remote(&p.to_string_lossy()) { p.extension().is_none() } else { p.is_dir() }
}

/// Settings, usage counters and log. GIMBO_START_HOME moves them (tests, second copy).
pub fn home_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("GIMBO_START_HOME").filter(|h| !h.is_empty()) {
        return h.into();
    }
    // a test run leaves the folder of the one who works here alone
    if cfg!(test) {
        return std::env::temp_dir().join("GimboStart-Test");
    }
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir()).join("GimboStart")
}
pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}
/// One line, and no longer than anybody reads: other programs can write anything.
pub fn tidy(s: &str) -> String {
    // (Edge writes its name with a letter nobody sees)
    let unseen = |c: &char| matches!(c, '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{2060}' | '\u{FEFF}');
    s.chars().filter(|c| !unseen(c)).map(|c| if c.is_control() { ' ' } else { c }).take(200).collect::<String>().trim().to_string()
}

/// Nothing leaves the test run: no shutdown, no launching.
pub fn dry() -> bool {
    std::env::var_os("GIMBO_START_DRY").is_some()
}

/// One line in gimbo-start.log, which starts over at 256 KB.
pub fn log(msg: &str) {
    let dir = home_dir();
    let p = dir.join("gimbo-start.log");
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::rename(&p, dir.join("gimbo-start.old.log"));
    }
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let _ = writeln!(f, "{:04}-{:02}-{:02} {:02}:{:02}:{:02}  {msg}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    }
}

/// Writes beside the file, flushes, then swaps: a power cut leaves the old or the new one, never half.
pub fn write_safe(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    // a name of its own: the folder may be anybody's
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".gimbo-tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let write = || {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()
    };
    // half of it (a full disk) is of no use to anybody
    write().and_then(|()| rename(&tmp, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
/// A virus scanner or backup may hold the file for a moment.
pub fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    for i in 0..6 {
        if std::fs::rename(from, to).is_ok() {
            return Ok(());
        }
        // waiting does not help: it is not there, or nothing may be written over that one
        if !from.exists() || to.metadata().is_ok_and(|m| m.permissions().readonly()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15 << i));
    }
    std::fs::rename(from, to)
}

// ---------------------------------------------------------------- registry

pub fn reg_u32(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (k, n) = (wide(key), wide(name));
    let mut v = 0u32;
    let mut len = 4u32;
    unsafe {
        RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut len)).is_ok().then_some(v)
    }
}
pub fn reg_str(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (k, n) = (wide(key), wide(name));
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    unsafe {
        RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)).is_ok().then(|| from_wide(&buf))
    }
}
pub fn reg_binary(root: HKEY, key: &str, name: &str) -> Option<Vec<u8>> {
    let (k, n) = (wide(key), wide(name));
    let mut b = vec![0u8; 256];
    let mut len = b.len() as u32;
    unsafe {
        RegGetValueW(root, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr() as *mut _), Some(&mut len)).is_ok().then(|| {
            b.truncate(len as usize);
            b
        })
    }
}
fn reg_write(root: HKEY, key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> bool {
    reg_write_as(root, key, name, kind, data, REG_OPTION_NON_VOLATILE)
}
/// Gone when the user signs out.
pub fn reg_set_for_now(root: HKEY, key: &str, name: &str, v: &str) -> bool {
    let b: Vec<u8> = wide(v).iter().flat_map(|c| c.to_le_bytes()).collect();
    reg_write_as(root, key, name, REG_SZ, &b, REG_OPTION_VOLATILE)
}
fn reg_write_as(root: HKEY, key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8], how: REG_OPEN_CREATE_OPTIONS) -> bool {
    let (k, n) = (wide(key), wide(name));
    unsafe {
        let mut h = HKEY::default();
        if RegCreateKeyExW(root, PCWSTR(k.as_ptr()), None, None, how, KEY_SET_VALUE, None, &mut h, None).is_err() {
            return false;
        }
        let ok = RegSetValueExW(h, PCWSTR(n.as_ptr()), None, kind, Some(data)).is_ok();
        let _ = RegCloseKey(h);
        ok
    }
}
pub fn reg_set_u32(root: HKEY, key: &str, name: &str, v: u32) -> bool {
    reg_write(root, key, name, REG_DWORD, &v.to_le_bytes())
}
pub fn reg_set_str(root: HKEY, key: &str, name: &str, v: &str) -> bool {
    let b: Vec<u8> = wide(v).iter().flat_map(|c| c.to_le_bytes()).collect();
    reg_write(root, key, name, REG_SZ, &b)
}
/// A key with all below it.
pub fn reg_delete_tree(root: HKEY, key: &str) -> bool {
    let r = unsafe { RegDeleteTreeW(root, PCWSTR(wide(key).as_ptr())) };
    r.is_ok() || r == ERROR_FILE_NOT_FOUND
}
pub fn reg_delete(root: HKEY, key: &str, name: &str) -> bool {
    let (k, n) = (wide(key), wide(name));
    unsafe {
        let mut h = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(k.as_ptr()), None, KEY_SET_VALUE, &mut h).is_err() {
            return true;
        }
        let r = RegDeleteValueW(h, PCWSTR(n.as_ptr()));
        let _ = RegCloseKey(h);
        r.is_ok() || r == ERROR_FILE_NOT_FOUND
    }
}

// ---------------------------------------------------------------- text

/// For comparing and searching: lower case, umlauts and accents as their plain letter.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ø' | 'ō' | 'ő' => out.push('o'),
            'ü' | 'ù' | 'ú' | 'û' | 'ū' | 'ů' | 'ű' | 'ų' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => out.push('i'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ñ' | 'ń' | 'ň' | 'ņ' => out.push('n'),
            'ś' | 'š' | 'ş' | 'ș' => out.push('s'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'ł' | 'ľ' | 'ĺ' | 'ļ' => out.push('l'),
            'ď' | 'đ' => out.push('d'),
            'ť' | 'ţ' | 'ț' => out.push('t'),
            'ř' | 'ŕ' => out.push('r'),
            'ý' | 'ÿ' => out.push('y'),
            'ğ' | 'ģ' => out.push('g'),
            'ķ' => out.push('k'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            // signs of a letter written in two parts, as the Mac does
            '\u{300}'..='\u{36F}' => {}
            _ => out.push(c),
        }
    }
    out
}

/// %NAME% in a path replaced by the variable.
pub fn expand(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let w = wide(s);
    let mut buf = vec![0u16; 4096];
    let n = unsafe { windows::Win32::System::Environment::ExpandEnvironmentStringsW(PCWSTR(w.as_ptr()), Some(&mut buf)) } as usize;
    if n == 0 || n > buf.len() { s.to_string() } else { from_wide(&buf) }
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Runs `f` on its own thread with COM (single-threaded, as the shell wants it).
pub fn spawn_com(name: &str, f: impl FnOnce() + Send + 'static) {
    let r = std::thread::Builder::new().name(name.into()).spawn(move || unsafe {
        let ok = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED).is_ok();
        f();
        if ok {
            windows::Win32::System::Com::CoUninitialize();
        }
    });
    if let Err(e) = r {
        log(&format!("thread {name}: {e}"));
    }
}

pub fn from_b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}
pub fn to_b64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { A[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

pub fn light_apps() -> bool {
    reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme").unwrap_or(1) != 0
}
pub fn light_taskbar() -> bool {
    // a contrast theme has its own colours and leaves the switch as it was
    if crate::ui::high_contrast() {
        return bright(crate::ui::contrast_ground());
    }
    reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "SystemUsesLightTheme").unwrap_or(0) != 0
}
/// Dark signs are seen better on this colour (0xRRGGBB) than light ones.
fn bright(c: u32) -> bool {
    (c >> 16 & 255) * 299 + (c >> 8 & 255) * 587 + (c & 255) * 114 > 128_000
}
pub fn windows_accent() -> u32 {
    // stored as AABBGGRR
    let v = reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\DWM", "AccentColor").unwrap_or(0xFFD47800);
    (v & 0xFF) << 16 | (v & 0xFF00) | (v >> 16 & 0xFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_file_held_for_a_moment_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("gimbo-start-held-{}", std::process::id()));
        std::fs::create_dir_all(d.join("folder")).unwrap();
        std::fs::write(d.join("a"), "new").unwrap();
        // (1: others may read, not rename)
        let f = std::fs::OpenOptions::new().read(true).share_mode(1).open(d.join("a")).unwrap();
        assert!(std::fs::rename(d.join("a"), d.join("b")).is_err());
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(f);
        });
        rename(&d.join("a"), &d.join("b")).unwrap();
        t.join().unwrap();
        // nothing half is left beside it
        assert!(write_safe(&d.join("folder"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn signs_on_the_contrast_themes() {
        // the four of Windows: aquatic, desert, dusk, night sky
        assert_eq!([0x202020, 0xFFFAEF, 0x2D3236, 0x000000].map(bright), [false, true, false, false]);
    }
    #[test]
    fn folding() {
        assert_eq!(fold("Größe Café"), "grosse cafe");
        assert_eq!(fold("Škoda Łódź Dvořák Œuvre İstanbul Kőszeg Æther"), "skoda lodz dvorak oeuvre istanbul koszeg aether");
    }
    #[test]
    fn safe_write_replaces() {
        let p = std::env::temp_dir().join(format!("gimbo-start-test-{}.json", std::process::id()));
        write_safe(&p, b"a").unwrap();
        write_safe(&p, b"bb").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"bb");
        std::fs::remove_file(&p).unwrap();
    }
    #[test]
    fn a_write_protected_file_does_not_hold_up() {
        let p = std::env::temp_dir().join(format!("gimbo-start-ro-{}.json", std::process::id()));
        std::fs::write(&p, b"a").unwrap();
        let protect = |on| {
            let mut m = p.metadata().unwrap().permissions();
            m.set_readonly(on);
            std::fs::set_permissions(&p, m).unwrap();
        };
        protect(true);
        let t = std::time::Instant::now();
        assert!(write_safe(&p, b"b").is_err() && t.elapsed().as_millis() < 300);
        protect(false);
        write_safe(&p, b"b").unwrap();
        std::fs::remove_file(&p).unwrap();
    }
    #[test]
    fn letters_in_two_parts() {
        assert_eq!(fold("U\u{308}bung e\u{301}"), fold("\u{dc}bung \u{e9}"));
    }
    #[test]
    fn writing_leaves_the_neighbours_alone() {
        let d = std::env::temp_dir().join(format!("gimbo-start-write-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("plan.tmp"), "mein").unwrap();
        write_safe(&d.join("plan.json"), b"neu").unwrap();
        assert!(std::fs::read(d.join("plan.tmp")).unwrap() == b"mein" && std::fs::read(d.join("plan.json")).unwrap() == b"neu");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
