//! What is playing in any program, and the buttons for it: Windows' own media controls, the same
//! the lock screen shows. Asked only while the menu is open, on a thread of its own.

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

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
    Press(Key, Instant),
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
        self.say(Say::Press(k, Instant::now()), h, msg);
    }
    fn say(&mut self, s: Say, h: isize, msg: u32) {
        // the thread stays: one that hangs in a player's answer is not joined by more of them
        let t = self.to.get_or_insert_with(|| {
            let (t, r) = channel();
            let data = self.data.clone();
            util::spawn_com("player", move || {
                let mut on = false;
                let mut last = None;
                let mut missed = false;
                loop {
                    let s = if on || missed {
                        match r.recv_timeout(Duration::from_millis(if missed { 300 } else { 1000 })) {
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
                            (on, missed) = (false, false);
                            // the next time it may be something else, or nothing
                            last = None;
                            data.0.lock().unwrap().song = None;
                            continue;
                        }
                        Some(Say::Open(once)) => on = !once,
                        // pressed while the player gave no answer: too late now
                        Some(Say::Press(_, t)) if t.elapsed() > LONGEST => continue,
                        Some(Say::Press(k, _)) => {
                            let _ = press(k);
                            // the player needs a moment until it says something new
                            std::thread::sleep(Duration::from_millis(150));
                        }
                        None => {}
                    }
                    let now = ask().ok().flatten();
                    // between two tracks some players have none for a moment
                    let now = settle(&last, now, &mut missed);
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

/// No answer counts as none.
const LONGEST: Duration = Duration::from_secs(2);
/// Waits for what Windows asks another program, but not for ever.
macro_rules! wait {
    ($op:expr) => {{
        let op = $op;
        let t = Instant::now();
        while op.Status()?.0 == 0 {
            if t.elapsed() > LONGEST {
                let _ = op.Cancel();
                return Err(windows::Win32::Foundation::E_ABORT.into());
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        op.GetResults()
    }};
}

/// One answer without a song is not believed, two are.
fn settle(last: &Option<Song>, now: Option<Song>, missed: &mut bool) -> Option<Song> {
    *missed = now.is_none() && last.is_some() && !*missed;
    if *missed { last.clone() } else { now }
}

fn session() -> windows::core::Result<GlobalSystemMediaTransportControlsSession> {
    wait!(GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?)?.GetCurrentSession()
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
    let p = wait!(s.TryGetMediaPropertiesAsync()?)?;
    let (title, artist) = (util::tidy(&p.Title()?.to_string_lossy()), util::tidy(&p.Artist()?.to_string_lossy()));
    if title.is_empty() && artist.is_empty() {
        return Ok(None);
    }
    Ok(Some(Song { title, artist, playing: st != S::Paused, back: c.IsPreviousEnabled().unwrap_or(false), next: c.IsNextEnabled().unwrap_or(false) }))
}
fn press(k: Key) -> windows::core::Result<bool> {
    let s = session()?;
    match k {
        Key::Back => wait!(s.TrySkipPreviousAsync()?),
        Key::Toggle => wait!(s.TryTogglePlayPauseAsync()?),
        Key::Next => wait!(s.TrySkipNextAsync()?),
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
        assert_eq!(util::tidy(" a\r\nb "), "a  b");
        assert_eq!(util::tidy(&"x".repeat(999)).len(), 200);
    }
    #[test]
    fn a_gap_between_two_tracks() {
        let (a, b) = (Some(Song { title: "A".into(), ..Default::default() }), Some(Song { title: "B".into(), ..Default::default() }));
        let mut m = false;
        assert_eq!((settle(&None, None, &mut m), m), (None, false));
        assert_eq!((settle(&a, None, &mut m), m), (a.clone(), true));
        assert_eq!((settle(&a, b.clone(), &mut m), m), (b.clone(), false));
        assert!(settle(&b, None, &mut m) == b && settle(&b, None, &mut m).is_none() && !m);
    }
}
