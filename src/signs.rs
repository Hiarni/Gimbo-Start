//! The signs and colours to choose from for the side bar.

use crate::ui::contrast;
use crate::gfx::{Color, hex};
use crate::util::{self, tr};

pub const COLOURS: [u32; 8] = [0xF5A550, 0x4CC2FF, 0x6CCB5F, 0xFF7A90, 0xB58BFF, 0xFFD257, 0x3DD6C4, 0xF2F2F4];

/// Sign, what it is called in German and English, and more words it is found by.
type Sign = (char, &'static str, &'static str, &'static str);
type Set = (&'static str, &'static str, &'static [Sign]);

const ALL: &[Set] = &[
    (
        "Ordner und Dateien",
        "Folders and files",
        &[
            ('\u{E8B7}', "Ordner", "Folder", "ordner folder"),
            ('\u{E838}', "Offener Ordner", "Open folder", "ordner offen folder open"),
            ('\u{E8F4}', "Neuer Ordner", "New folder", "neuer ordner new folder"),
            ('\u{E8DE}', "In Ordner verschieben", "Move to folder", "verschieben ordner move folder"),
            ('\u{E8A5}', "Dokument", "Document", "dokument datei document file"),
            ('\u{E896}', "Download", "Download", "download herunterladen laden"),
            ('\u{E898}', "Upload", "Upload", "upload hochladen"),
            ('\u{E8B9}', "Bilder", "Pictures", "bilder fotos galerie pictures photos gallery"),
            ('\u{E8D6}', "Musik", "Music", "musik note music"),
            ('\u{E714}', "Video", "Video", "video film kamera camera movie"),
            ('\u{E8F1}', "Bibliothek", "Library", "bibliothek buecher bücher library books"),
            ('\u{E8E5}', "Öffnen", "Open", "oeffnen öffnen open"),
            ('\u{E74E}', "Speichern", "Save", "speichern diskette save"),
            ('\u{E7B8}', "Archiv", "Archive", "archiv kiste archive box"),
            ('\u{EC50}', "Explorer", "File Explorer", "explorer dateien files"),
        ],
    ),
    (
        "Geräte",
        "Devices",
        &[
            ('\u{E7F4}', "Bildschirm", "Screen", "bildschirm monitor pc computer screen"),
            ('\u{E770}', "Laptop", "Laptop", "laptop notebook pc computer"),
            ('\u{E8EA}', "Handy", "Mobile phone", "handy telefon smartphone phone mobile"),
            ('\u{E7F6}', "Kopfhörer", "Headphones", "kopfhoerer kopfhörer headphones audio"),
            ('\u{E720}', "Mikrofon", "Microphone", "mikrofon microphone"),
            ('\u{E722}', "Kamera", "Camera", "kamera foto camera photo"),
            ('\u{E749}', "Drucker", "Printer", "drucker printer"),
            ('\u{E88E}', "USB-Stick", "USB stick", "usb stick"),
            ('\u{EDA2}', "Festplatte", "Drive", "festplatte laufwerk datentraeger datenträger drive disk"),
            ('\u{E7FC}', "Spiele", "Games", "spiele controller gamepad games"),
            ('\u{E839}', "Netzwerkkabel", "Ethernet", "netzwerk kabel lan ethernet network"),
            ('\u{E968}', "Netzwerk", "Network", "netzwerk server network"),
            ('\u{E701}', "WLAN", "Wi-Fi", "wlan funk wifi wireless"),
            ('\u{E702}', "Bluetooth", "Bluetooth", "bluetooth"),
            ('\u{E83F}', "Akku", "Battery", "akku batterie battery"),
            ('\u{E772}', "Geräte", "Devices", "geraete geräte devices"),
        ],
    ),
    (
        "Arbeit und Alltag",
        "Work and everyday",
        &[
            ('\u{E715}', "E-Mail", "E-mail", "mail post brief e-mail letter"),
            ('\u{E787}', "Kalender", "Calendar", "kalender termin calendar date"),
            ('\u{E716}', "Leute", "People", "leute kontakte people contacts"),
            ('\u{E77B}', "Person", "Person", "person konto benutzer user account"),
            ('\u{E8BD}', "Nachricht", "Message", "chat nachricht message"),
            ('\u{E717}', "Telefon", "Phone call", "telefon anruf phone call"),
            ('\u{E825}', "Bank", "Bank", "bank geld money"),
            ('\u{E8C7}', "Karte", "Card", "karte zahlen kreditkarte card pay"),
            ('\u{E7BF}', "Einkaufswagen", "Shopping cart", "einkaufen wagen shopping cart"),
            ('\u{E70B}', "Notiz", "Note", "notiz zettel note"),
            ('\u{E8EF}', "Taschenrechner", "Calculator", "rechner taschenrechner calculator"),
            ('\u{E80F}', "Haus", "Home", "haus start home house"),
            ('\u{E709}', "Flugzeug", "Plane", "flugzeug reise plane travel"),
            ('\u{E706}', "Sonne", "Sun", "sonne wetter hell sun weather"),
            ('\u{E753}', "Wolke", "Cloud", "wolke cloud"),
            ('\u{E8FC}', "Desktop", "Desktop", "desktop fenster window"),
        ],
    ),
    (
        "Werkzeuge",
        "Tools",
        &[
            ('\u{E713}', "Zahnrad", "Gear", "einstellungen zahnrad settings gear"),
            ('\u{E9E9}', "Regler", "Sliders", "regler systemsteuerung sliders control"),
            ('\u{E756}', "Terminal", "Terminal", "terminal konsole befehl console command"),
            ('\u{E943}', "Code", "Code", "code programmieren entwickeln develop"),
            ('\u{E90F}', "Werkzeug", "Tool", "werkzeug reparieren schraubenschluessel schraubenschlüssel repair tool wrench"),
            ('\u{E9D9}', "Auslastung", "Load", "auslastung puls task-manager load diagnostics"),
            ('\u{E74D}', "Papierkorb", "Bin", "papierkorb loeschen löschen trash delete bin"),
            ('\u{E72E}', "Schloss", "Lock", "schloss sperren sicher lock safe"),
            ('\u{E8D7}', "Schlüssel", "Key", "schluessel schlüssel passwort key password"),
            ('\u{E777}', "Neu starten", "Restart", "neu starten restart"),
            ('\u{E895}', "Abgleich", "Sync", "abgleich aktualisieren sync update"),
            ('\u{E7AC}', "Ausführen", "Run", "ausfuehren ausführen starten run"),
            ('\u{E721}', "Lupe", "Magnifier", "suche lupe search"),
            ('\u{E8B0}', "Mauszeiger", "Mouse pointer", "maus zeiger mouse pointer"),
            ('\u{E912}', "Dienste", "Services", "dienste services"),
            ('\u{E74C}', "Bausteine", "Blocks", "bausteine registrierung registry blocks"),
            ('\u{E7C3}', "Protokoll", "Log", "ereignisse protokoll seite events log page"),
        ],
    ),
    (
        "Zeichen",
        "Symbols",
        &[
            ('\u{E734}', "Stern", "Star", "stern star"),
            ('\u{E735}', "Voller Stern", "Filled star", "stern voll star filled"),
            ('\u{EB51}', "Herz", "Heart", "herz heart"),
            ('\u{E945}', "Blitz", "Lightning", "blitz strom lightning power"),
            ('\u{E7C1}', "Flagge", "Flag", "flagge fahne flag"),
            ('\u{E8E1}', "Daumen hoch", "Thumbs up", "daumen gut like thumb"),
            ('\u{E718}', "Nadel", "Pin", "anheften nadel pin"),
            ('\u{E774}', "Weltkugel", "Globe", "welt web internet globe"),
            ('\u{E8D4}', "Ausweis", "Badge", "ausweis kontakt badge contact"),
            ('\u{E76E}', "Smiley", "Smiley", "smiley lachen smile emoji"),
            ('\u{E946}', "Info", "Information", "info information"),
            ('\u{E9CE}', "Fragezeichen", "Question mark", "frage hilfe help question"),
            ('\u{E73E}', "Haken", "Check mark", "haken fertig check done"),
            ('\u{E710}', "Plus", "Plus", "plus neu new add"),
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
            (tr(de, en), v.iter().filter(|s| { let own = util::fold(&format!("{} {} {}", s.1, s.2, s.3)); words.iter().all(|w| own.contains(w) || head.contains(w)) }).map(|s| s.0).collect::<Vec<_>>())
        })
        .filter(|g| !g.1.is_empty())
        .collect()
}
/// What a screen reader calls it.
pub fn name(c: char) -> String {
    ALL.iter().flat_map(|g| g.2).find(|s| s.0 == c).map_or("", |s| tr(s.1, s.2)).to_string()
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
            // told apart by their names as well, in both languages
            assert!(!v[..i].iter().any(|b| b.1 == a.1 || b.2 == a.2), "{} {}", a.1, a.2);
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
