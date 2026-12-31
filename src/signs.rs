//! The signs and colours to choose from for the side bar.

use crate::ui::contrast;
use crate::gfx::{Color, hex};
use crate::util::{self, tr};

pub const COLOURS: [u32; 8] = [0xF5A550, 0x4CC2FF, 0x6CCB5F, 0xFF7A90, 0xB58BFF, 0xFFD257, 0x3DD6C4, 0xF2F2F4];

/// Sign, and the words it is found by (German and English in one).
type Sign = (char, &'static str);
type Set = (&'static str, &'static str, &'static [Sign]);

const ALL: &[Set] = &[
    (
        "Ordner und Dateien",
        "Folders and files",
        &[
            ('\u{E8B7}', "ordner folder"),
            ('\u{E838}', "ordner offen folder open"),
            ('\u{E8F4}', "neuer ordner new folder"),
            ('\u{E8DE}', "verschieben ordner move folder"),
            ('\u{E8A5}', "dokument datei document file"),
            ('\u{E896}', "download herunterladen laden"),
            ('\u{E898}', "upload hochladen"),
            ('\u{E8B9}', "bilder fotos galerie pictures photos gallery"),
            ('\u{E8D6}', "musik note music"),
            ('\u{E714}', "video film kamera camera movie"),
            ('\u{E8F1}', "bibliothek buecher bücher library books"),
            ('\u{E8E5}', "oeffnen öffnen open"),
            ('\u{E74E}', "speichern diskette save"),
            ('\u{E7B8}', "archiv kiste archive box"),
            ('\u{EC50}', "explorer dateien files"),
        ],
    ),
    (
        "Geräte",
        "Devices",
        &[
            ('\u{E7F4}', "bildschirm monitor pc computer screen"),
            ('\u{E770}', "laptop notebook pc computer"),
            ('\u{E8EA}', "handy telefon smartphone phone mobile"),
            ('\u{E7F6}', "kopfhoerer kopfhörer headphones audio"),
            ('\u{E720}', "mikrofon microphone"),
            ('\u{E722}', "kamera foto camera photo"),
            ('\u{E749}', "drucker printer"),
            ('\u{E88E}', "usb stick"),
            ('\u{EDA2}', "festplatte laufwerk datentraeger datenträger drive disk"),
            ('\u{E7FC}', "spiele controller gamepad games"),
            ('\u{E839}', "netzwerk kabel lan ethernet network"),
            ('\u{E968}', "netzwerk server network"),
            ('\u{E701}', "wlan funk wifi wireless"),
            ('\u{E702}', "bluetooth"),
            ('\u{E83F}', "akku batterie battery"),
            ('\u{E772}', "geraete geräte devices"),
        ],
    ),
    (
        "Arbeit und Alltag",
        "Work and everyday",
        &[
            ('\u{E715}', "mail post brief e-mail letter"),
            ('\u{E787}', "kalender termin calendar date"),
            ('\u{E716}', "leute kontakte people contacts"),
            ('\u{E77B}', "person konto benutzer user account"),
            ('\u{E8BD}', "chat nachricht message"),
            ('\u{E717}', "telefon anruf phone call"),
            ('\u{E825}', "bank geld money"),
            ('\u{E8C7}', "karte zahlen kreditkarte card pay"),
            ('\u{E7BF}', "einkaufen wagen shopping cart"),
            ('\u{E70B}', "notiz zettel note"),
            ('\u{E8EF}', "rechner taschenrechner calculator"),
            ('\u{E80F}', "haus start home house"),
            ('\u{E709}', "flugzeug reise plane travel"),
            ('\u{E706}', "sonne wetter hell sun weather"),
            ('\u{E753}', "wolke cloud"),
            ('\u{E8FC}', "desktop fenster window"),
        ],
    ),
    (
        "Werkzeuge",
        "Tools",
        &[
            ('\u{E713}', "einstellungen zahnrad settings gear"),
            ('\u{E9E9}', "regler systemsteuerung sliders control"),
            ('\u{E756}', "terminal konsole befehl console command"),
            ('\u{E943}', "code programmieren entwickeln develop"),
            ('\u{E90F}', "werkzeug reparieren schraubenschluessel schraubenschlüssel repair tool wrench"),
            ('\u{E9D9}', "auslastung puls task-manager load diagnostics"),
            ('\u{E74D}', "papierkorb loeschen löschen trash delete bin"),
            ('\u{E72E}', "schloss sperren sicher lock safe"),
            ('\u{E8D7}', "schluessel schlüssel passwort key password"),
            ('\u{E777}', "neu starten restart"),
            ('\u{E895}', "abgleich aktualisieren sync update"),
            ('\u{E7AC}', "ausfuehren ausführen starten run"),
            ('\u{E721}', "suche lupe search"),
            ('\u{E8B0}', "maus zeiger mouse pointer"),
            ('\u{E912}', "dienste services"),
            ('\u{E74C}', "bausteine registrierung registry blocks"),
            ('\u{E7C3}', "ereignisse protokoll seite events log page"),
        ],
    ),
    (
        "Zeichen",
        "Symbols",
        &[
            ('\u{E734}', "stern star"),
            ('\u{E735}', "stern voll star filled"),
            ('\u{EB51}', "herz heart"),
            ('\u{E945}', "blitz strom lightning power"),
            ('\u{E7C1}', "flagge fahne flag"),
            ('\u{E8E1}', "daumen gut like thumb"),
            ('\u{E718}', "anheften nadel pin"),
            ('\u{E774}', "welt web internet globe"),
            ('\u{E8D4}', "ausweis kontakt badge contact"),
            ('\u{E76E}', "smiley lachen smile emoji"),
            ('\u{E946}', "info information"),
            ('\u{E9CE}', "frage hilfe help question"),
            ('\u{E73E}', "haken fertig check done"),
            ('\u{E710}', "plus neu new add"),
        ],
    ),
];

/// What fits the words, by groups; everything for no words at all.
pub fn find(q: &str) -> Vec<(&'static str, Vec<char>)> {
    let q = util::fold(q);
    let words: Vec<&str> = q.split_whitespace().collect();
    ALL.iter()
        .map(|(de, en, v)| {
            let head = util::fold(&format!("{de} {en}"));
            (tr(de, en), v.iter().filter(|s| { let own = util::fold(s.1); words.iter().all(|w| own.contains(w) || head.contains(w)) }).map(|s| s.0).collect::<Vec<_>>())
        })
        .filter(|g| !g.1.is_empty())
        .collect()
}
/// What a screen reader calls it.
pub fn name(c: char) -> String {
    let w = ALL.iter().flat_map(|g| g.2).find(|s| s.0 == c).map_or("", |s| s.1);
    let mut it = w.split_whitespace();
    (if util::german() { it.next() } else { it.next_back() }).unwrap_or_default().to_string()
}

/// The colour an entry has when all are colourful. The same target always has the same.
pub fn colour_of(target: &str) -> u32 {
    let fixed = match target.strip_prefix("known:") {
        Some("home" | "computer" | "run") => 0,
        Some("downloads" | "desktop" | "network" | "devices") => 1,
        Some("settings" | "taskmgr" | "disks") => 2,
        Some("pictures" | "videos" | "trash") => 3,
        Some("control" | "music" | "services" | "powershell") => 4,
        Some("documents" | "explorer" | "events") => 5,
        Some(_) => 6,
        None => target.to_lowercase().bytes().fold(7usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize)) % 7,
    };
    COLOURS[fixed]
}
/// Dark or light on a plate of this colour.
pub fn on(c: Color) -> Color {
    let (d, l) = (hex(0x17181B), hex(0xFFFFFF));
    if contrast(c, d) >= contrast(c, l) { d } else { l }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_sign_once_and_with_words() {
        let v: Vec<Sign> = ALL.iter().flat_map(|g| g.2.iter().copied()).collect();
        for (i, a) in v.iter().enumerate() {
            assert!(!v[..i].iter().any(|b| b.0 == a.0), "{:x}", a.0 as u32);
            assert!(crate::cfg::is_sign(a.0) && !name(a.0).is_empty());
        }
        // everything Windows' places use can be chosen again
        assert!(crate::known::ALL.iter().all(|k| v.iter().any(|s| s.0 == k.glyph)));
    }
    #[test]
    fn found_by_words() {
        assert_eq!(find("").iter().map(|g| g.1.len()).sum::<usize>(), ALL.iter().map(|g| g.2.len()).sum::<usize>());
        assert!(find("Kamera").iter().any(|g| g.1.contains(&'\u{E722}')));
        assert!(find("drucker").len() == 1 && find("xyzzy").is_empty());
    }
    #[test]
    fn plates_can_be_read() {
        for c in COLOURS {
            assert!(contrast(on(hex(c)), hex(c)) >= 4.5, "{c:x}");
        }
    }
}
