//! Name and picture of the account.

use std::sync::Arc;

use windows::Win32::Foundation::*;
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PWSTR;

use crate::app::User;
use crate::util;

/// May ask the network (accounts of a company), so never on the thread of the windows. The name is
/// asked for until it is known.
pub fn read() -> User {
    static NAME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let name = known(&mut NAME.lock().unwrap(), full_name);
    User { full: name.is_some(), name: name.unwrap_or_else(|| std::env::var("USERNAME").unwrap_or_default()), picture: picture().map(Arc::new), small: None }
}
/// Right after signing in the company may not answer yet: that is not kept.
fn known(have: &mut Option<String>, ask: impl Fn() -> String) -> Option<String> {
    if have.is_none() {
        *have = Some(ask()).filter(|n| !n.trim().is_empty());
    }
    have.clone()
}
fn full_name() -> String {
    let mut b = [0u16; 256];
    let mut n = b.len() as u32;
    if unsafe { GetUserNameExW(NameDisplay, Some(PWSTR(b.as_mut_ptr())), &mut n) } { util::from_wide(&b) } else { String::new() }
}

/// Who is signed in, as Windows counts users.
pub fn sid() -> Option<String> {
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        let mut b = [0u64; 32];
        let mut n = 0;
        let ok = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as *mut _), size_of_val(&b) as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        if !ok {
            return None;
        }
        let u = &*(b.as_ptr() as *const TOKEN_USER);
        let mut p = PWSTR::null();
        ConvertSidToStringSidW(u.User.Sid, &mut p).ok()?;
        let s = p.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(p.0 as *mut _)));
        s
    }
}

fn picture() -> Option<crate::symbol::Img> {
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{}", sid()?);
    ["Image96", "Image192", "Image240", "Image64"].iter().find_map(|n| util::reg_str(HKEY_LOCAL_MACHINE, &key, n)).and_then(|p| crate::gfx::load_picture(&p, 96))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_full_name_may_come_later() {
        let mut have = None;
        assert_eq!(super::known(&mut have, String::new), None);
        assert_eq!(super::known(&mut have, || "Max Muster".into()).as_deref(), Some("Max Muster"));
        assert_eq!(super::known(&mut have, || panic!()).as_deref(), Some("Max Muster"));
    }
}
