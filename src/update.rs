//! Program update from the GitHub releases, as in the other Gimbo apps: look for a newer
//! version, show what is new, load the portable ZIP, check SHA-256 and the Gimbo signature,
//! swap the program file and start again.
//!
//! Also the built-in changelog (CHANGELOG.md / CHANGELOG.en.md), so the list works offline.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use windows::Win32::Foundation::HWND;
use windows::Win32::Security::Cryptography::*;

use crate::cfg::Updates;
use crate::util::{self, tr};

pub const REPO: &str = "Hiarni/Gimbo-Start";
/// ECDSA P-256, the same for all Gimbo apps.
const RELEASE_KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY17IkfehibhVpfmGC4h0kt1b6QXaCzVynZzdr0Ibz7iSvvnkT+8VSGMuR5zUBccxXTsyIMCxtP+lw90BXVDVWg==";
const EXE: &str = "GimboStart.exe";
/// The setup's id (installer/GimboStart.iss).
const APP_ID: &str = "{B7C41E52-90D3-4F6A-8E1B-3A5D72C9F014}";

pub type Ver = (u32, u32, u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Ver,
    pub zip_name: String,
    pub zip_url: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub signed: bool,
    pub news: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Idle,
    Checking,
    Current,
    Available(Release),
    Failed(String),
    Loading { done: u64, total: u64 },
    Installing,
    /// loaded and checked; put in place when nobody is at the PC
    Staged(Release, PathBuf),
    /// the new file is in place: start it and end this one
    Placed,
}

pub struct State {
    pub status: Status,
    /// when GitHub last answered, unix seconds
    pub checked: u64,
    /// where the program replaced by the update lies now
    old: Option<PathBuf>,
    stop: Arc<AtomicBool>,
}
pub type Shared = Arc<Mutex<State>>;

pub fn shared() -> Shared {
    Arc::new(Mutex::new(State { status: Status::Idle, checked: 0, old: None, stop: Arc::new(AtomicBool::new(false)) }))
}

pub fn parse_version(s: &str) -> Option<Ver> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut it = core.split('.').map(|p| p.parse::<u32>());
    let a = it.next()?.ok()?;
    let b = it.next().unwrap_or(Ok(0)).ok()?;
    let c = it.next().unwrap_or(Ok(0)).ok()?;
    Some((a, b, c))
}

pub fn current() -> Ver {
    parse_version(env!("CARGO_PKG_VERSION")).unwrap_or((0, 0, 0))
}

pub fn ver_text(v: Ver) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

/// The version worth a hint in the menu. `found` is what was found before this start.
pub fn hint(s: &Status, found: &str, mode: Updates) -> Option<Ver> {
    match (mode, s) {
        // "automatic" does it alone, except where the signature is missing
        (Updates::Auto, Status::Available(r)) => (!r.signed).then_some(r.version),
        // and except where it did not work out: no right to write there, say
        (Updates::Auto, Status::Failed(_)) => parse_version(found).filter(|v| *v > current()),
        (Updates::Notify, Status::Available(r)) => Some(r.version),
        (Updates::Notify, Status::Idle | Status::Checking | Status::Failed(_)) => parse_version(found).filter(|v| *v > current()),
        _ => None,
    }
}

// ---------------------------------------------------------------- checking

fn busy(s: &Status) -> bool {
    matches!(s, Status::Checking | Status::Loading { .. } | Status::Installing | Status::Staged(..) | Status::Placed)
}

/// Asks GitHub in the background; the window gets `msg` when the state changed.
pub fn check(state: &Shared, hwnd: HWND, msg: u32, quiet: bool) {
    {
        let mut s = state.lock().unwrap();
        if busy(&s.status) {
            return;
        }
        if !quiet {
            s.status = Status::Checking;
        }
    }
    let (st, h) = (state.clone(), hwnd.0 as isize);
    spawn("update-check", move || {
        let r = fetch_latest();
        let mut s = st.lock().unwrap();
        if matches!(r, Ok(Some(_))) {
            s.checked = util::unix_now();
        }
        // an update started meanwhile goes on
        if !busy(&s.status) || s.status == Status::Checking {
            s.status = match r {
                Ok(Some(rel)) if rel.version > current() => Status::Available(rel),
                Ok(Some(_)) => Status::Current,
                Ok(None) => Status::Failed(tr("Auf GitHub liegt noch kein passendes Paket", "There is no matching package on GitHub yet").into()),
                Err(e) => {
                    util::log(&format!("update check: {e}"));
                    if quiet && s.status != Status::Checking { s.status.clone() } else { Status::Failed(e) }
                }
            };
        }
        drop(s);
        crate::app::post(h, msg, 0);
    });
}
fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(f) {
        util::log(&format!("{name}: {e}"));
    }
}

fn fetch_latest() -> Result<Option<Release>, String> {
    let r = crate::net::open(&format!("https://api.github.com/repos/{REPO}/releases/latest"), "application/vnd.github+json")?;
    match r.status {
        200 => {}
        404 => return Err(tr("Auf GitHub ist noch keine Version abrufbar", "No version can be fetched from GitHub yet").into()),
        403 | 429 => return Err(tr("GitHub-Limit erreicht, später noch einmal", "GitHub limit reached, try again later").into()),
        s => return Err(format!("GitHub: HTTP {s}")),
    }
    let j: Value = serde_json::from_slice(&r.body(4 << 20)?).map_err(|_| tr("Antwort von GitHub unlesbar", "Unreadable answer from GitHub").to_string())?;
    Ok(parse_release(&j, RELEASE_KEY))
}

pub fn parse_release(j: &Value, key: &str) -> Option<Release> {
    let is = |k: &str| j[k].as_bool().unwrap_or(false);
    if is("draft") || is("prerelease") {
        return None;
    }
    let tag = j["tag_name"].as_str()?;
    // "v1.3.0-beta" is not 1.3.0
    let version = parse_version(tag).filter(|_| !tag.contains('-'))?;
    let notes = j["body"].as_str().unwrap_or("");
    for a in j["assets"].as_array()? {
        let (name, url) = (a["name"].as_str().unwrap_or(""), a["browser_download_url"].as_str().unwrap_or(""));
        let low = name.to_ascii_lowercase();
        if !low.ends_with(".zip") || !low.contains("portable") || !url.starts_with("https://") || name.contains(['\\', '/', ':']) {
            continue;
        }
        let sha = a["digest"].as_str().and_then(|s| s.strip_prefix("sha256:")).map(|s| s.to_ascii_lowercase());
        // the signature counts only for a package of exactly this version
        let signed = sha.as_deref().is_some_and(|sha| name.contains(&format!("-{tag}-")) && is_signed(notes, name, sha, key));
        return Some(Release { version, zip_name: name.into(), zip_url: url.into(), size: a["size"].as_u64().unwrap_or(0), sha256: sha, signed, news: news(notes, util::german()) });
    }
    None
}

/// The invisible block at the end of the release notes: "<name> <signature base64>" per
/// package, signed over "<name>\n<sha256 lowercase>".
pub fn is_signed(notes: &str, name: &str, sha256: &str, key: &str) -> bool {
    let Some(sig) = notes.lines().find_map(|l| l.trim().strip_prefix(name).and_then(|r| r.strip_prefix(' ')).map(str::trim)) else {
        return false;
    };
    let (Some(sig), Some(spki)) = (util::from_b64(sig), util::from_b64(key)) else { return false };
    verify_p256(&spki, format!("{name}\n{}", sha256.to_ascii_lowercase()).as_bytes(), &sig)
}

/// None when Windows could not do it (never a wrong one).
pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out).is_ok().then_some(out) }
}

/// ECDSA P-256 over SHA-256, signature as r‖s (what .NET's VerifyData uses).
fn verify_p256(spki: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    if spki.len() < 65 || sig.len() != 64 {
        return false;
    }
    let point = &spki[spki.len() - 65..];
    if point[0] != 4 {
        return false;
    }
    let mut blob = Vec::with_capacity(8 + 64);
    blob.extend_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(&point[1..]);
    let Some(hash) = sha256(msg) else { return false };
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_ECDSA_P256_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).is_err() {
            return false;
        }
        let mut key = BCRYPT_KEY_HANDLE::default();
        let ok = BCryptImportKeyPair(alg, None, BCRYPT_ECCPUBLIC_BLOB, &mut key, &blob, 0).is_ok()
            && BCryptVerifySignature(key, None, &hash, sig, BCRYPT_FLAGS(0)).is_ok();
        if !key.is_invalid() {
            let _ = BCryptDestroyKey(key);
        }
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        ok
    }
}

/// Main points of the release notes ("* " lines) in the language shown.
pub fn news(notes: &str, german: bool) -> Vec<String> {
    let mut de = Vec::new();
    let mut en = Vec::new();
    let mut english = false;
    // the fold-out list of fixes sits inside each language: skipped, not the end
    let mut folded = false;
    for l in notes.lines() {
        let t = l.trim();
        if t.starts_with("<!--") {
            break;
        }
        if t.starts_with("<details") {
            folded = true;
        }
        if folded {
            folded = !t.contains("</details>");
            continue;
        }
        if t.starts_with('#') || t.starts_with("**") {
            let low = t.to_ascii_lowercase();
            if low.contains("english") || t.contains("🇬🇧") {
                english = true;
            } else if low.contains("deutsch") || t.contains("🇩🇪") {
                english = false;
            }
            continue;
        }
        if let Some(p) = t.strip_prefix("* ").or_else(|| t.strip_prefix("- ")) {
            (if english { &mut en } else { &mut de }).push(plain(p));
        }
    }
    let pick = if german || en.is_empty() { de } else { en };
    pick.into_iter().take(8).collect()
}

// ---------------------------------------------------------------- installing

/// Loads and checks in the background. `now`: put in place at once, else wait for a quiet moment.
pub fn fetch(state: &Shared, rel: Release, hwnd: HWND, msg: u32, now: bool) {
    let stop = {
        let mut s = state.lock().unwrap();
        if busy(&s.status) {
            return;
        }
        s.stop.store(false, Ordering::Relaxed);
        s.status = Status::Loading { done: 0, total: rel.size };
        s.stop.clone()
    };
    let (st, h) = (state.clone(), hwnd.0 as isize);
    spawn("update-load", move || {
        let r = or_newer(rel, |r| stage(&st, r, h, msg, &stop), || if stop.load(Ordering::Relaxed) { None } else { fetch_latest().ok().flatten() });
        let r = r.and_then(|(rel, exe)| if now { put_in_place(&exe).map(|old| { st.lock().unwrap().old = Some(old); Status::Placed }) } else { Ok(Status::Staged(rel, exe)) });
        st.lock().unwrap().status = r.unwrap_or_else(|e| {
            util::log(&format!("update: {e}"));
            Status::Failed(e)
        });
        crate::app::post(h, msg, 0);
    });
}
/// Found some time ago, a newer one may have taken its place since, and then this one is gone.
fn or_newer<T>(rel: Release, mut get: impl FnMut(&Release) -> Result<T, String>, latest: impl FnOnce() -> Option<Release>) -> Result<(Release, T), String> {
    match get(&rel) {
        Ok(t) => Ok((rel, t)),
        Err(e) => match latest().filter(|n| n.version > rel.version) {
            Some(n) => get(&n).map(|t| (n, t)),
            None => Err(e),
        },
    }
}
pub fn cancel(state: &Shared) {
    state.lock().unwrap().stop.store(true, Ordering::Relaxed);
}
/// Puts a loaded update in place; true when the new version can be started.
pub fn place_staged(state: &Shared) -> bool {
    let mut s = state.lock().unwrap();
    let Status::Staged(_, exe) = &s.status else { return false };
    let r = put_in_place(exe);
    s.old = r.as_ref().ok().cloned();
    s.status = match r {
        Ok(_) => Status::Placed,
        Err(e) => {
            util::log(&format!("update: {e}"));
            Status::Failed(e)
        }
    };
    s.status == Status::Placed
}

/// The new version cannot be started: the one running gets its place back.
pub fn take_back(state: &Shared) -> bool {
    let Some(old) = state.lock().unwrap().old.take() else { return false };
    let exe = util::exe_path();
    let back = back(&old, &exe);
    if let Err(e) = &back {
        util::log(&format!("update: not taken back: {e}"));
    } else {
        set_display_version(&ver_text(current()));
    }
    back.is_ok()
}
fn back(old: &Path, exe: &Path) -> std::io::Result<()> {
    let mut aside = exe.as_os_str().to_owned();
    aside.push(".new");
    let aside = PathBuf::from(aside);
    // the virus scanner may have taken the new one away
    let moved = util::rename(exe, &aside).is_ok();
    util::rename(old, exe).inspect_err(|_| {
        if moved {
            let _ = util::rename(&aside, exe);
        }
    })
}

fn exe_dir() -> PathBuf {
    util::exe_path().parent().map(Path::to_path_buf).unwrap_or_default()
}
fn work_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("GimboStart").join("update")
}

/// Download, SHA-256, signature, unpack, version: the checked new program, nothing changed yet.
fn stage(st: &Shared, rel: &Release, h: isize, msg: u32, stop: &AtomicBool) -> Result<PathBuf, String> {
    // without the Gimbo signature nothing is loaded: a taken-over GitHub account alone must not
    // be able to spread an update
    if !rel.signed {
        return Err(tr("Dieses Update hat keine gültige Gimbo-Signatur und wird darum nicht installiert. Es wurde nichts geändert.", "This update has no valid Gimbo signature and is therefore not installed. Nothing was changed.").into());
    }
    let Some(want) = rel.sha256.clone() else { return Err("SHA-256".into()) };
    let probe = exe_dir().join(".gimbo-write-test");
    if std::fs::write(&probe, b"x").is_err() {
        return Err(tr("Kein Schreibrecht im Programmordner: bitte das Setup von GitHub laden", "No write access to the program folder: please get the setup from GitHub").into());
    }
    let _ = std::fs::remove_file(&probe);
    let work = work_dir();
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let zip = work.join(&rel.zip_name);
    let mut last = std::time::Instant::now();
    crate::net::download(
        &rel.zip_url,
        &zip,
        &mut |done, total| {
            if last.elapsed().as_millis() > 150 {
                last = std::time::Instant::now();
                st.lock().unwrap().status = Status::Loading { done, total };
                crate::app::post(h, msg, 0);
            }
        },
        &|| stop.load(Ordering::Relaxed),
    )?;
    st.lock().unwrap().status = Status::Installing;
    crate::app::post(h, msg, 0);
    // a few MB: read whole
    let sum = std::fs::read(&zip).ok().and_then(|b| sha256(&b)).map(|h| h.iter().map(|b| format!("{b:02x}")).collect::<String>());
    if sum.as_deref() != Some(want.as_str()) {
        return Err(tr("Prüfsumme stimmt nicht, nichts geändert", "Checksum mismatch, nothing changed").into());
    }
    let out = work.join("neu");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    if !unzip(&zip, &out) {
        return Err(tr("Paket lässt sich nicht entpacken", "The package cannot be unpacked").into());
    }
    let exe = out.join(EXE);
    if file_version(&exe) != Some(rel.version) {
        return Err(tr("Version im Paket passt nicht, nichts geändert", "Version in the package does not match, nothing changed").into());
    }
    Ok(exe)
}

/// Windows' own tar reads ZIP files.
fn unzip(zip: &Path, to: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    let tar = PathBuf::from(util::expand(r"%windir%\System32\tar.exe"));
    // (names below its folder: tar does not understand every sign in a user's name)
    let at = zip.parent().unwrap_or(Path::new("."));
    let here = |p: &Path| p.strip_prefix(at).unwrap_or(p).to_path_buf();
    std::process::Command::new(tar).current_dir(at).arg("-xf").arg(here(zip)).arg("-C").arg(here(to)).creation_flags(0x0800_0000).status().is_ok_and(|s| s.success())
}

fn file_version(exe: &Path) -> Option<Ver> {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW};
    use windows::core::{PCWSTR, w};
    let p = util::wide_os(exe.as_os_str());
    let p = PCWSTR(p.as_ptr());
    unsafe {
        let n = GetFileVersionInfoSizeW(p, None);
        if n == 0 {
            return None;
        }
        // aligned: the block holds 32 bit numbers
        let mut buf = vec![0u32; n as usize / 4 + 1];
        GetFileVersionInfoW(p, None, n, buf.as_mut_ptr() as *mut _).ok()?;
        let mut q = std::ptr::null_mut();
        let mut len = 0;
        if !VerQueryValueW(buf.as_ptr() as *const _, w!("\\"), &mut q, &mut len).as_bool() || q.is_null() {
            return None;
        }
        let f = &*(q as *const VS_FIXEDFILEINFO);
        Some((f.dwProductVersionMS >> 16, f.dwProductVersionMS & 0xFFFF, f.dwProductVersionLS >> 16))
    }
}

fn put_in_place(new: &Path) -> Result<PathBuf, String> {
    let v = file_version(new);
    let old = swap(new, &util::exe_path())?;
    if let Some(v) = v {
        set_display_version(&ver_text(v));
    }
    Ok(old)
}

/// Held while there may be no program in its place.
static SWAPPING: std::sync::Mutex<()> = std::sync::Mutex::new(());
static ENDING: AtomicBool = AtomicBool::new(false);
/// Before ending: waits for a swap to be over, and lets none begin.
pub fn settle() {
    ENDING.store(true, Ordering::SeqCst);
    drop(SWAPPING.lock());
}
/// Copies the new program beside the running one (".new"), then only renames: the running one
/// aside (".old", Windows allows that), the new one in its place. Ending waits for that, see `settle`.
/// On any error the old one comes back. Returns where the old one lies.
fn swap(new: &Path, exe: &Path) -> Result<PathBuf, String> {
    let with = |x: &str| {
        let mut n = exe.as_os_str().to_owned();
        n.push(x);
        PathBuf::from(n)
    };
    let fresh = with(".new");
    let copy = || -> std::io::Result<()> {
        std::fs::copy(new, &fresh)?;
        // on the disk before anything is renamed: a power cut must not leave a file of zeros
        std::fs::OpenOptions::new().write(true).open(&fresh)?.sync_all()
    };
    if let Err(e) = copy() {
        let _ = std::fs::remove_file(&fresh);
        return Err(e.to_string());
    }
    let mut old = with(".old");
    let mut k = 1;
    while old.exists() && std::fs::remove_file(&old).is_err() {
        old = with(&format!(".{k}.old"));
        k += 1;
    }
    let _held = SWAPPING.lock();
    if ENDING.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&fresh);
        return Err("ending".into());
    }
    // a virus scanner looks at what is new: until it is done the present one stays in its place, so
    // that there is a program at any moment but the shortest
    wait_free(&fresh);
    if let Err(e) = util::rename(exe, &old) {
        let _ = std::fs::remove_file(&fresh);
        return Err(e.to_string());
    }
    if let Err(e) = util::rename(&fresh, exe) {
        if let Err(e) = util::rename(&old, exe) {
            util::log(&format!("the present version could not be put back: {e}"));
        }
        let _ = std::fs::remove_file(&fresh);
        return Err(e.to_string());
    }
    Ok(old)
}

/// The setup's entry in "Apps" shows the new version too; a portable copy elsewhere leaves it alone.
fn set_display_version(v: &str) {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{APP_ID}_is1");
    if util::reg_str(HKEY_CURRENT_USER, &key, "InstallLocation").is_some_and(|at| same_dir(&at, &exe_dir().to_string_lossy())) {
        util::reg_set_str(HKEY_CURRENT_USER, &key, "DisplayVersion", v);
    }
}

fn same_dir(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

/// Waits until nobody holds the file any more, for two seconds at most.
fn wait_free(p: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE: u32 = 0x1_0000;
    for _ in 0..40 {
        match std::fs::OpenOptions::new().access_mode(DELETE).share_mode(0).open(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(50)),
            _ => return,
        }
    }
}

/// What an update left behind: "GimboStart.exe.new", ".old", ".<n>.old".
fn leftover(name: &str, exe: &str) -> bool {
    let Some(rest) = name.get(..exe.len()).filter(|n| n.eq_ignore_ascii_case(exe)).map(|_| &name[exe.len()..]) else { return false };
    rest == ".new" || rest.strip_suffix(".old").is_some_and(|k| k.is_empty() || k.strip_prefix('.').is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())))
}
/// Runs once after the start.
pub fn cleanup(state: &Shared) {
    let st = state.clone();
    spawn("update-clean", move || {
        std::thread::sleep(std::time::Duration::from_secs(5));
        // held until all is gone: no update begins in the middle of it
        let s = st.lock().unwrap();
        if busy(&s.status) && s.status != Status::Checking {
            return;
        }
        let exe = util::exe_path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        for e in std::fs::read_dir(exe_dir()).into_iter().flatten().flatten() {
            if leftover(&e.file_name().to_string_lossy(), &exe) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let _ = std::fs::remove_dir_all(work_dir());
    });
}

// ---------------------------------------------------------------- changelog

#[derive(Clone, Debug)]
pub struct Entry {
    pub version: String,
    pub points: Vec<String>,
    /// (area, what is better now)
    pub fixes: Vec<(String, String)>,
}

/// Markdown to plain text: links keep their text, ** and ` go.
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match (after.find("]("), after.find(')')) {
            (Some(j), Some(k)) if j < k => {
                out.push_str(&after[..j]);
                rest = &after[k + 1..];
            }
            _ => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "").trim().to_string()
}

pub fn parse_changelog(md: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for l in md.lines() {
        let t = l.trim();
        if let Some(v) = t.strip_prefix("## ") {
            out.push(Entry { version: v.trim().to_string(), points: Vec::new(), fixes: Vec::new() });
            continue;
        }
        let Some(e) = out.last_mut() else { continue };
        if let Some(p) = t.strip_prefix("- ") {
            e.points.push(plain(p));
        } else if t.starts_with('|') && !t.starts_with("|:") && !t.starts_with("| Bereich") && !t.starts_with("| Area") {
            let cells: Vec<&str> = t.trim_matches('|').split('|').map(str::trim).collect();
            if cells.len() >= 2 {
                let area = cells[0].split("alt=\"").nth(1).and_then(|a| a.split('"').next()).unwrap_or(cells[0]).to_string();
                e.fixes.push((plain(&area), plain(cells[1])));
            }
        }
    }
    out
}

pub fn changelog() -> Vec<Entry> {
    parse_changelog(if util::german() { include_str!("../CHANGELOG.md") } else { include_str!("../CHANGELOG.en.md") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gimbo-start-upd-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap_or_default()
    }

    #[test]
    fn when_the_menu_points_to_a_new_version() {
        let r = |signed| Release { version: (99, 0, 0), zip_name: String::new(), zip_url: String::new(), size: 0, sha256: None, signed, news: Vec::new() };
        let new = Some((99, 0, 0));
        assert_eq!(hint(&Status::Available(r(true)), "", Updates::Notify), new);
        assert_eq!(hint(&Status::Available(r(true)), "", Updates::Off), None);
        // automatic installs what is signed by itself
        assert_eq!((hint(&Status::Available(r(true)), "", Updates::Auto), hint(&Status::Available(r(false)), "", Updates::Auto)), (None, new));
        // found before the start, or offline now
        assert_eq!((hint(&Status::Idle, "99.0.0", Updates::Notify), hint(&Status::Failed("x".into()), "99.0.0", Updates::Notify)), (new, new));
        assert_eq!((hint(&Status::Failed("x".into()), "99.0.0", Updates::Auto), hint(&Status::Failed("x".into()), "", Updates::Auto), hint(&Status::Idle, "99.0.0", Updates::Auto)), (new, None, None));
        // installed meanwhile, never found, or on its way
        assert_eq!((hint(&Status::Idle, &ver_text(current()), Updates::Notify), hint(&Status::Idle, "", Updates::Notify)), (None, None));
        assert_eq!((hint(&Status::Current, "99.0.0", Updates::Notify), hint(&Status::Installing, "99.0.0", Updates::Notify)), (None, None));
    }
    #[test]
    fn a_version_replaced_since_it_was_found_gives_way_to_the_newer_one() {
        let r = |v: u32| Release { version: (v, 0, 0), zip_name: String::new(), zip_url: String::new(), size: 0, sha256: None, signed: true, news: Vec::new() };
        let get = |gone: u32| move |r: &Release| if r.version.0 == gone { Err("HTTP 404".to_string()) } else { Ok(r.version.0) };
        let show = |x: Result<(Release, u32), String>| x.map(|(r, n)| (r.version.0, n));
        assert_eq!(show(or_newer(r(2), get(9), || unreachable!())), Ok((2, 2)));
        assert_eq!(show(or_newer(r(2), get(2), || Some(r(3)))), Ok((3, 3)));
        for n in [None, Some(r(2)), Some(r(1))] {
            assert_eq!(show(or_newer(r(2), get(2), || n)), Err("HTTP 404".into()));
        }
    }
    #[test]
    fn swap_and_undo() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = dir("swap");
        let (new, exe) = (d.join("neu.exe"), d.join(EXE));
        std::fs::write(&new, "neu").unwrap();
        std::fs::write(&exe, "alt").unwrap();
        // the old one cannot be moved aside: it stays, nothing is left over
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&exe).unwrap();
        assert!(swap(&new, &exe).is_err());
        drop(lock);
        assert_eq!((read(&exe).as_str(), d.join("GimboStart.exe.new").exists()), ("alt", false));
        swap(&new, &exe).unwrap();
        assert_eq!((read(&exe), read(&d.join("GimboStart.exe.old"))), ("neu".into(), "alt".into()));
        // the new one is missing: the program stays
        assert!(swap(&d.join("weg.exe"), &exe).is_err());
        assert_eq!(read(&exe), "neu");
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn only_our_leftovers() {
        for n in ["GimboStart.exe.old", "GimboStart.exe.2.old", "gimbostart.EXE.new"] {
            assert!(leftover(n, EXE), "{n}");
        }
        for n in ["GimboStart.exe", "Bericht.docx.old", "GimboStart.exe.x.old", "GimboStart.exe..old", "Gimbö.old"] {
            assert!(!leftover(n, EXE), "{n}");
        }
    }
    #[test]
    fn reads_the_version_of_a_program() {
        assert!(file_version(Path::new(&util::expand(r"%windir%\explorer.exe"))).is_some_and(|v| v.0 >= 6));
        assert_eq!(file_version(Path::new("gibt-es-nicht.exe")), None);
    }
    #[test]
    fn unpacks_a_zip() {
        let d = dir("zip");
        std::fs::write(d.join(EXE), "x").unwrap();
        let tar = util::expand(r"%windir%\System32\tar.exe");
        assert!(std::process::Command::new(tar).creation_flags(0x0800_0000).args(["-a", "-cf"]).arg(d.join("p.zip")).arg("-C").arg(&d).arg(EXE).status().unwrap().success());
        std::fs::create_dir(d.join("neu")).unwrap();
        assert!(unzip(&d.join("p.zip"), &d.join("neu")));
        assert_eq!(read(&d.join("neu").join(EXE)), "x");
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn versions_and_text() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert!(parse_version("v1.10.0") > parse_version("v1.9.9") && parse_version("x").is_none());
        assert_eq!(plain("**Neu:** [Link](https://x) und `code`"), "Neu: Link und code");
        let n = "### <img alt='DE'> Deutsch\n\n* Neu A\n\n<details>\n- nicht\n</details>\n\n### <img alt='GB'> English\n\n* New A\n\n<!-- gimbo-signature\n- x\n-->\n";
        assert_eq!(news(n, true), ["Neu A"]);
        assert_eq!(news(n, false), ["New A"]);
        assert!(!changelog().is_empty() && !changelog()[0].points.is_empty());
    }
    #[test]
    fn only_a_real_signature_passes() {
        // made with the Gimbo key for an invented package
        let name = "Gimbo-Viewer-v9.9.9-Portable-win-x64.zip";
        let sha = "ab".repeat(32);
        let notes = format!("* Neu\n\n<!-- gimbo-signature\n{name} jMS7BtW5sK72IUKmCu74txnfRlxHpLPp29eJsmdvP2voSCKxPqR3SeRna1KAQjA2OUBPz7NzBeiYQEjWOhbPSQ==\n-->\n");
        let j = |sha: &str, tag: &str| serde_json::json!({"tag_name": tag, "body": notes, "assets": [{"name": name, "browser_download_url": format!("https://x/{name}"), "size": 5, "digest": format!("sha256:{sha}")}]});
        let r = parse_release(&j(&sha, "v9.9.9"), RELEASE_KEY).unwrap();
        assert!(r.signed && r.version == (9, 9, 9));
        assert!(!parse_release(&j(&"ac".repeat(32), "v9.9.9"), RELEASE_KEY).unwrap().signed);
        // an old signed package under a newer number
        assert!(!parse_release(&j(&sha, "v9.9.10"), RELEASE_KEY).unwrap().signed);
        assert!(!is_signed(&notes, "other.zip", &sha, RELEASE_KEY));
    }
    #[test]
    fn the_old_version_comes_back() {
        let d = dir("zurueck");
        let (new, exe) = (d.join("neu.exe"), d.join(EXE));
        std::fs::write(&new, "neu").unwrap();
        std::fs::write(&exe, "alt").unwrap();
        let old = swap(&new, &exe).unwrap();
        back(&old, &exe).unwrap();
        assert_eq!(read(&exe), "alt");
        // the new one is gone altogether
        let old = swap(&new, &exe).unwrap();
        std::fs::remove_file(&exe).unwrap();
        back(&old, &exe).unwrap();
        assert_eq!(read(&exe), "alt");
        assert!(back(&d.join("weg"), &exe).is_err() && read(&exe) == "alt");
        // the new one is held for good: the program is back in its place, nothing lies about
        {
            let p = d.join("GimboStart.exe.new");
            let (tell, told) = std::sync::mpsc::channel::<()>();
            let t = std::thread::spawn(move || {
                // (may be written, but not renamed)
                let f = (0..2000).find_map(|_| std::fs::OpenOptions::new().read(true).share_mode(3).open(&p).map_err(|_| std::thread::sleep(std::time::Duration::from_millis(1))).ok());
                let _ = told.recv();
                f.is_some()
            });
            std::fs::write(&new, vec![b'n'; 4 << 20]).unwrap();
            assert!(swap(&new, &exe).is_err());
            assert!(read(&exe) == "alt" && !d.join("GimboStart.exe.old").exists());
            tell.send(()).unwrap();
            assert!(t.join().unwrap());
            std::fs::write(&new, "neu").unwrap();
        }
        // taken back while it runs
        {
            let run = d.join("läuft.exe");
            std::fs::copy(util::expand(r"%windir%\System32\cmd.exe"), &run).unwrap();
            let old = d.join("vorher.exe");
            std::fs::write(&old, "alt").unwrap();
            let mut c = std::process::Command::new(&run).creation_flags(0x0800_0000).args(["/c", "set /p x="]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
            let r = back(&old, &run);
            let on = c.try_wait().unwrap().is_none();
            drop(c.stdin.take());
            let _ = c.wait();
            r.unwrap();
            assert!(on && read(&run) == "alt");
        }
        // the virus scanner holds the new one for a moment: before it is put in place, and after
        use std::os::windows::fs::OpenOptionsExt;
        let hold = |p: PathBuf| {
            let (tell, told) = std::sync::mpsc::channel();
            let t = std::thread::spawn(move || {
                let f = (0..200).find_map(|_| std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).map_err(|_| std::thread::sleep(std::time::Duration::from_millis(2))).ok());
                let _ = tell.send(f.is_some());
                std::thread::sleep(std::time::Duration::from_millis(250));
            });
            (t, told)
        };
        let old = swap(&new, &exe).unwrap();
        let (t, told) = hold(exe.clone());
        assert!(told.recv().unwrap());
        back(&old, &exe).unwrap();
        t.join().unwrap();
        assert_eq!(read(&exe), "alt");
        let f = d.join("gehalten.exe");
        std::fs::write(&f, "x").unwrap();
        let (t, told) = hold(f.clone());
        assert!(told.recv().unwrap());
        let now = std::time::Instant::now();
        wait_free(&f);
        assert!((150..1500).contains(&now.elapsed().as_millis()));
        t.join().unwrap();
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn unpacks_below_any_name() {
        let d = std::env::temp_dir().join(format!("gimbo-\u{65e5}\u{672c}-{}", std::process::id()));
        std::fs::create_dir_all(d.join("neu")).unwrap();
        std::fs::write(d.join(EXE), "x").unwrap();
        let tar = util::expand(r"%windir%\System32\tar.exe");
        assert!(std::process::Command::new(tar).current_dir(&d).creation_flags(0x0800_0000).args(["-a", "-cf", "p.zip", EXE]).status().unwrap().success());
        assert!(unzip(&d.join("p.zip"), &d.join("neu")) && read(&d.join("neu").join(EXE)) == "x");
        let _ = std::fs::remove_dir_all(d);
    }
}
