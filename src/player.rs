//! What is playing in any program, and the buttons for it: Windows' own media controls, the same
//! the lock screen shows. Asked only while the menu is open, on a thread of its own.

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use windows::Media::Control::*;

use crate::util;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub back: bool,
    pub next: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Back,
    Toggle,
    Next,
}
enum Say {
    /// the menu opened: ask now and every second; `once`: only now
    Open(bool),
    Close,
    Press(Key),
}
#[derive(Default)]
struct Shared {
    /// how often it was asked, so that somebody can wait for the next answer
    no: u32,
    song: Option<Song>,
}
#[derive(Default)]
pub struct Player {
    data: Arc<(Mutex<Shared>, Condvar)>,
    to: Option<Sender<Say>>,
}

impl Player {
    pub fn song(&self) -> Option<Song> {
        self.data.0.lock().unwrap().song.clone()
    }
    /// Starts asking. Waits a moment for the first answer, so that the menu opens with the right
    /// height; when Windows takes longer, `msg` tells about it.
    pub fn open(&mut self, h: isize, msg: u32, once: bool) {
        let no = self.data.0.lock().unwrap().no;
        self.say(Say::Open(once), h, msg);
        if !once {
            let g = self.data.0.lock().unwrap();
            let _ = self.data.1.wait_timeout_while(g, Duration::from_millis(40), |s| s.no == no);
        }
    }
    pub fn close(&mut self) {
        if let Some(t) = &self.to {
            let _ = t.send(Say::Close);
        }
    }
    pub fn press(&mut self, k: Key, h: isize, msg: u32) {
        self.say(Say::Press(k), h, msg);
    }
    fn say(&mut self, s: Say, h: isize, msg: u32) {
        // the thread stays: one that hangs in a player's answer is not joined by more of them
        let t = self.to.get_or_insert_with(|| {
            let (t, r) = channel();
            let data = self.data.clone();
            util::spawn_com("player", move || {
                let mut on = false;
                let mut last = None;
                loop {
                    let s = if on {
                        match r.recv_timeout(Duration::from_millis(1000)) {
                            Ok(s) => Some(s),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(_) => return,
                        }
                    } else {
                        match r.recv() {
                            Ok(s) => Some(s),
                            Err(_) => return,
                        }
                    };
                    match s {
                        Some(Say::Close) => {
                            on = false;
                            continue;
                        }
                        Some(Say::Open(once)) => on = !once,
                        Some(Say::Press(k)) => {
                            let _ = press(k);
                            // the player needs a moment until it says something new
                            std::thread::sleep(Duration::from_millis(150));
                        }
                        None => {}
                    }
                    let now = ask().ok().flatten();
                    {
                        let mut g = data.0.lock().unwrap();
                        g.no = g.no.wrapping_add(1);
                        g.song = now.clone();
                    }
                    data.1.notify_all();
                    if now != last {
                        last = now;
                        crate::app::post(h, msg, 1);
                    }
                }
            });
            t
        });
        let _ = t.send(s);
    }
}

fn session() -> windows::core::Result<GlobalSystemMediaTransportControlsSession> {
    GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?.GetCurrentSession()
}
/// None: nothing is playing or paused.
fn ask() -> windows::core::Result<Option<Song>> {
    use GlobalSystemMediaTransportControlsSessionPlaybackStatus as S;
    let s = session()?;
    let i = s.GetPlaybackInfo()?;
    let st = i.PlaybackStatus()?;
    if !matches!(st, S::Playing | S::Paused | S::Changing) {
        return Ok(None);
    }
    let c = i.Controls()?;
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let (title, artist) = (tidy(&p.Title()?.to_string_lossy()), tidy(&p.Artist()?.to_string_lossy()));
    if title.is_empty() && artist.is_empty() {
        return Ok(None);
    }
    Ok(Some(Song { title, artist, playing: st != S::Paused, back: c.IsPreviousEnabled().unwrap_or(false), next: c.IsNextEnabled().unwrap_or(false) }))
}
/// One line, and no longer than anybody reads: a web page can write anything here.
fn tidy(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect::<String>().trim().to_string()
}
fn press(k: Key) -> windows::core::Result<bool> {
    let s = session()?;
    match k {
        Key::Back => s.TrySkipPreviousAsync()?.join(),
        Key::Toggle => s.TryTogglePlayPauseAsync()?.join(),
        Key::Next => s.TrySkipNextAsync()?.join(),
    }
}

// ---------------------------------------------------------------- battery

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    /// plugged in
    pub mains: bool,
    pub charging: bool,
    /// seconds left, when Windows knows
    pub left: Option<u32>,
}
pub fn battery() -> Option<Battery> {
    let mut s = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
    unsafe { windows::Win32::System::Power::GetSystemPowerStatus(&mut s) }.ok()?;
    read(s.ACLineStatus, s.BatteryFlag, s.BatteryLifePercent, s.BatteryLifeTime)
}
fn read(mains: u8, flag: u8, percent: u8, left: u32) -> Option<Battery> {
    // 128: none built in, 255: not known
    (flag & 128 == 0 && percent <= 100).then(|| Battery { percent, mains: mains == 1, charging: flag & 8 != 0, left: (mains != 1 && left != u32::MAX && left > 0).then_some(left) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pc_without_a_battery() {
        assert_eq!((read(1, 128, 255, u32::MAX), read(255, 255, 255, u32::MAX), read(0, 1, 255, 9)), (None, None, None));
        assert_eq!(read(0, 1, 73, 15000), Some(Battery { percent: 73, mains: false, charging: false, left: Some(15000) }));
        assert_eq!(read(1, 8, 40, 15000), Some(Battery { percent: 40, mains: true, charging: true, left: None }));
        assert_eq!(read(0, 0, 50, u32::MAX).unwrap().left, None);
    }
    #[test]
    fn answers_and_ends() {
        let mut p = Player::default();
        // whether something plays here or not: it answers, and does not hold anybody up
        let t = std::time::Instant::now();
        p.open(0, 0, false);
        assert!(t.elapsed().as_millis() < 500, "{:?}", t.elapsed());
        let g = p.data.0.lock().unwrap();
        let (g, late) = p.data.1.wait_timeout_while(g, Duration::from_secs(5), |s| s.no == 0).unwrap();
        println!("first answer after {:?}, song: {}", t.elapsed(), g.song.is_some());
        drop(g);
        assert!(!late.timed_out());
        p.close();
        assert_eq!(tidy(" a\r\nb "), "a  b");
        assert_eq!(tidy(&"x".repeat(999)).len(), 200);
    }
}
