//! Places the side bar knows by name ("known:downloads"): text, sign and how they open.

use std::path::PathBuf;

use windows::Win32::UI::Shell::*;
use windows::core::GUID;

use crate::util::{self, tr};

pub struct Known {
    pub key: &'static str,
    pub de: &'static str,
    pub en: &'static str,
    pub glyph: char,
    pub open: Open,
}
pub enum Open {
    Folder(GUID),
    /// program and parameters
    Run(&'static str, &'static str),
}
use Open::*;

pub const ALL: &[Known] = &[
    Known { key: "home", de: "Persönlicher Ordner", en: "Personal folder", glyph: '\u{E77B}', open: Folder(FOLDERID_Profile) },
    Known { key: "desktop", de: "Desktop", en: "Desktop", glyph: '\u{E8FC}', open: Folder(FOLDERID_Desktop) },
    Known { key: "documents", de: "Dokumente", en: "Documents", glyph: '\u{E8A5}', open: Folder(FOLDERID_Documents) },
    Known { key: "downloads", de: "Downloads", en: "Downloads", glyph: '\u{E896}', open: Folder(FOLDERID_Downloads) },
    Known { key: "pictures", de: "Bilder", en: "Pictures", glyph: '\u{E8B9}', open: Folder(FOLDERID_Pictures) },
    Known { key: "music", de: "Musik", en: "Music", glyph: '\u{E8D6}', open: Folder(FOLDERID_Music) },
    Known { key: "videos", de: "Videos", en: "Videos", glyph: '\u{E714}', open: Folder(FOLDERID_Videos) },
    Known { key: "computer", de: "Dieser PC", en: "This PC", glyph: '\u{E7F4}', open: Run("explorer.exe", "shell:MyComputerFolder") },
    Known { key: "network", de: "Netzwerk", en: "Network", glyph: '\u{E968}', open: Run("explorer.exe", "shell:NetworkPlacesFolder") },
    Known { key: "trash", de: "Papierkorb", en: "Recycle Bin", glyph: '\u{E74D}', open: Run("explorer.exe", "shell:RecycleBinFolder") },
    Known { key: "explorer", de: "Explorer", en: "File Explorer", glyph: '\u{EC50}', open: Run("explorer.exe", "") },
    Known { key: "settings", de: "Einstellungen", en: "Settings", glyph: '\u{E713}', open: Run("ms-settings:", "") },
    Known { key: "control", de: "Systemsteuerung", en: "Control Panel", glyph: '\u{E9E9}', open: Run("control.exe", "") },
    Known { key: "terminal", de: "Windows-Terminal", en: "Windows Terminal", glyph: '\u{E756}', open: Run("wt.exe", "") },
    Known { key: "cmd", de: "Eingabeaufforderung", en: "Command Prompt", glyph: '\u{E943}', open: Run("cmd.exe", "") },
    Known { key: "powershell", de: "PowerShell", en: "PowerShell", glyph: '\u{E943}', open: Run("powershell.exe", "") },
    Known { key: "taskmgr", de: "Task-Manager", en: "Task Manager", glyph: '\u{E9D9}', open: Run("taskmgr.exe", "") },
    Known { key: "devices", de: "Geräte-Manager", en: "Device Manager", glyph: '\u{E772}', open: Run("devmgmt.msc", "") },
    Known { key: "disks", de: "Datenträgerverwaltung", en: "Disk Management", glyph: '\u{EDA2}', open: Run("diskmgmt.msc", "") },
    Known { key: "services", de: "Dienste", en: "Services", glyph: '\u{E912}', open: Run("services.msc", "") },
    Known { key: "events", de: "Ereignisanzeige", en: "Event Viewer", glyph: '\u{E7C3}', open: Run("eventvwr.msc", "") },
    Known { key: "regedit", de: "Registrierungs-Editor", en: "Registry Editor", glyph: '\u{E74C}', open: Run("regedit.exe", "") },
    Known { key: "run", de: "Ausführen …", en: "Run …", glyph: '\u{E7AC}', open: Run("run", "") },
];

pub fn find(target: &str) -> Option<&'static Known> {
    let k = target.strip_prefix("known:")?;
    ALL.iter().find(|n| n.key == k)
}

impl Known {
    pub fn name(&self) -> &'static str {
        tr(self.de, self.en)
    }
    pub fn folder(&self) -> Option<PathBuf> {
        match &self.open {
            // (there or not: one on a server that is off would keep the menu waiting)
            Folder(id) => util::folder_to_be(id),
            Run(..) => None,
        }
    }
}

/// The folder behind "known:…" or a path.
pub fn folder_of(target: &str) -> Option<PathBuf> {
    match target.strip_prefix("known:") {
        Some(_) => find(target)?.folder(),
        None => Some(PathBuf::from(util::expand(target))),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn defaults_are_known() {
        let c = crate::cfg::Config::default();
        for s in c.side.iter().map(|s| &s.target).chain(&c.folders).filter(|t| *t != "-") {
            assert!(super::find(s).is_some(), "{s}");
        }
        for (i, a) in super::ALL.iter().enumerate() {
            assert!(!super::ALL[..i].iter().any(|b| b.key == a.key));
        }
    }
}
