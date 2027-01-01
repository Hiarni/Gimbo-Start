//! Searching: programs, Windows settings, files, sums. Matching runs in memory on every key;
//! only the list of files is collected on a worker, and forgotten when the menu closes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{Interface, PCWSTR};

use crate::cfg::Engine;
use crate::util;

// ---------------------------------------------------------------- matching

/// How well `key` (folded) fits the words of `query` (folded). None = not at all.
pub fn score(query: &str, key: &str) -> Option<i32> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    if key == query {
        return Some(5000);
    }
    let mut sum = 0;
    for w in query.split_whitespace() {
        sum += word(w, key)?;
    }
    if key.starts_with(query) {
        sum += 200;
    }
    // of two equal hits the shorter name is meant
    Some(sum * 4 - (key.chars().count() as i32).min(60))
}

fn word(w: &str, key: &str) -> Option<i32> {
    let mut best = None;
    for (i, _) in key.match_indices(w) {
        let start = i == 0 || !key[..i].chars().next_back().is_some_and(char::is_alphanumeric);
        best = best.max(Some(if start { 100 } else { 50 }));
    }
    if best.is_some() {
        return best;
    }
    // first letters: "vsc" finds "Visual Studio Code"
    let n = w.chars().count();
    if n >= 2 {
        let firsts: String = key.split(|c: char| !c.is_alphanumeric()).filter_map(|p| p.chars().next()).collect();
        if firsts.contains(w) {
            return Some(70);
        }
    }
    // letters in order, beginning at the start of a word: "ntpd" finds "notepad"
    if n >= 3 {
        let mut it = key.chars();
        if key.starts_with(&w[..w.chars().next()?.len_utf8()]) && w.chars().all(|c| it.any(|k| k == c)) {
            return Some(15);
        }
        // one letter wrong, missing or swapped at the start of a word
        if n >= 4 && key.split(|c: char| !c.is_alphanumeric()).any(|p| near(w, p)) {
            return Some(12);
        }
    }
    None
}

/// `w` is the beginning of `p` with at most one typing mistake.
fn near(w: &str, p: &str) -> bool {
    // (most words end here)
    if w.chars().next() != p.chars().next() {
        return false;
    }
    let (a, b): (Vec<char>, Vec<char>) = (w.chars().collect(), p.chars().collect());
    let i = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    // the whole word, and one letter too many
    if i >= b.len() {
        return a.len() == i + 1;
    }
    if i == 0 || i >= a.len() {
        return false;
    }
    let rest = |a: &[char], b: &[char]| b.len() >= a.len() && a == &b[..a.len()];
    rest(&a[i + 1..], &b[i + 1..]) || rest(&a[i + 1..], &b[i..]) || rest(&a[i..], &b[i + 1..]) || (a.len() > i + 1 && b.len() > i + 1 && a[i] == b[i + 1] && a[i + 1] == b[i] && rest(&a[i + 2..], &b[i + 2..]))
}

// ---------------------------------------------------------------- sums

/// "12,5*3" → 37.5. Only for texts that are a sum, not for "7-zip" or "2024".
pub fn calc(s: &str) -> Option<f64> {
    let t: Vec<char> = s.trim().trim_end_matches('=').chars().filter(|c| !c.is_whitespace()).collect();
    // error codes (0x80070005) and dates are looked for, not worked out
    let date = t.len() == 10 && t.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == '-' } else { c.is_ascii_digit() });
    // 31/12/2026
    let text: String = t.iter().collect();
    let day = text.split('/').map(|g| (g.len(), g.bytes().all(|b| b.is_ascii_digit()))).collect::<Vec<_>>();
    let date = date || matches!(day[..], [(1 | 2, true), (1 | 2, true), (4, true)]);
    if date || t.starts_with(&['0', 'x']) || !t.iter().any(|c| c.is_ascii_digit()) || !t.iter().skip(1).any(|c| "+-*/^x×÷:%−".contains(*c)) || t.len() > 200 {
        return None;
    }
    // an address of the network, also where every part has three digits
    let head: String = t.iter().take_while(|c| c.is_ascii_digit() || **c == '.').collect();
    if head.split('.').count() == 4 && head.split('.').all(|g| g.parse::<u8>().is_ok()) && matches!(t.get(head.len()), None | Some('/' | ':' | '-' | '−')) {
        return None;
    }
    let mut p = Calc { t, i: 0, deep: 0 };
    let v = p.sum()?;
    (p.i == p.t.len() && v.is_finite()).then_some(v)
}
struct Calc {
    t: Vec<char>,
    i: usize,
    deep: u32,
}
impl Calc {
    fn eat(&mut self, set: &str) -> Option<char> {
        let c = *self.t.get(self.i)?;
        set.contains(c).then(|| {
            self.i += 1;
            c
        })
    }
    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        // the largest so far: what binary numbers leave over comes from it
        let mut big = v.abs();
        while let Some(o) = self.eat("+-−") {
            // "200+10%": a share of what is there
            let at = self.i;
            let mut r = self.product()?;
            if self.t.get(self.i.wrapping_sub(1)) == Some(&'%') && self.t[at..self.i - 1].iter().all(|c| c.is_ascii_digit() || ",.".contains(*c)) {
                r *= v;
            }
            let s = if o == '+' { v + r } else { v - r };
            big = big.max(r.abs()).max(s.abs());
            // 0.1+0.2-0.3 and 100.1-100-0.1 are nothing
            v = if s.abs() < 1e-15 * big { 0.0 } else { s };
        }
        Some(v)
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        while let Some(o) = self.eat("*/x×÷:") {
            let r = self.power()?;
            v = if "*x×".contains(o) { v * r } else { v / r };
        }
        Some(v)
    }
    fn power(&mut self) -> Option<f64> {
        if self.eat("-−").is_some() {
            return self.power_guard().map(|v| -v);
        }
        let b = self.atom()?;
        if self.eat("^").is_some() { Some(b.powf(self.power_guard()?)) } else { Some(b) }
    }
    fn power_guard(&mut self) -> Option<f64> {
        self.deep += 1;
        let r = if self.deep > 60 { None } else { self.power() };
        self.deep -= 1;
        r
    }
    fn atom(&mut self) -> Option<f64> {
        let mut v = if self.eat("(").is_some() {
            self.deep += 1;
            if self.deep > 60 {
                return None;
            }
            let v = self.sum()?;
            self.eat(")")?;
            self.deep -= 1;
            v
        } else {
            let a = self.i;
            while self.t.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == ',' || *c == '.') {
                self.i += 1;
            }
            number(&self.t[a..self.i].iter().collect::<String>(), util::german())?
        };
        while self.eat("%").is_some() {
            v /= 100.0;
        }
        Some(v)
    }
}
/// "1.234,5", "1,234.5", "0,5", "1.5": the last separator is the decimal one, unless it repeats.
fn number(s: &str, german: bool) -> Option<f64> {
    // a telephone number
    if s.len() > 1 && s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let last = s.rfind([',', '.']);
    let t: String = match last {
        None => s.into(),
        Some(i) => {
            let sep = s[i..].chars().next()?;
            let same = s.matches(sep).count();
            let whole: String = s[..i].chars().filter(char::is_ascii_digit).collect();
            // "1.000" is a thousand in German, "1,000" in English; "0.125" and "1.5" are not
            let thousand = sep == if german { '.' } else { ',' } && s.len() - i == 4 && (1..=3).contains(&whole.len()) && !whole.starts_with('0');
            // several of them part groups of three, or it is an address like 192.168.1.1
            if same > 1 && !s.split(sep).enumerate().all(|(n, g)| g.bytes().all(|b| b.is_ascii_digit()) && if n == 0 { (1..=3).contains(&g.len()) } else { g.len() == 3 }) {
                return None;
            }
            if same > 1 || thousand { s.chars().filter(char::is_ascii_digit).collect() } else { format!("{whole}.{}", &s[i + 1..]) }
        }
    };
    if t == "." { None } else { t.parse().ok() }
}
pub fn show_number(v: f64) -> String {
    // no more digits than such a number holds
    let whole = if v.abs() >= 1.0 { v.abs().log10() as usize + 1 } else { 1 };
    let n = 15usize.saturating_sub(whole).min(10);
    let mut s = if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 1e-6) { format!("{v:e}") } else { format!("{v:.n$}") };
    if s.contains('.') && !s.contains('e') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if s == "-0" {
        s = "0".into();
    }
    if util::german() { s.replace('.', ",") } else { s }
}

// ---------------------------------------------------------------- units

/// Kind, how many of the kind's base unit it holds, sign, what people type (small letters).
/// Temperatures go by their own rule, see `kelvin`.
const UNITS: &[(char, f64, &str, &str)] = &[
    ('l', 0.001, "mm", "mm millimeter millimetre"),
    ('l', 0.01, "cm", "cm zentimeter centimeter centimetre"),
    ('l', 0.1, "dm", "dm dezimeter decimeter"),
    ('l', 1.0, "m", "m meter metre meters metres"),
    ('l', 1000.0, "km", "km kilometer kilometre kilometers kilometres"),
    ('l', 0.0254, "in", "zoll in inch inches \" ″"),
    ('l', 0.3048, "ft", "ft fuß fuss foot feet"),
    ('l', 0.9144, "yd", "yd yard yards"),
    ('l', 1609.344, "mi", "mi meile meilen mile miles"),
    ('l', 1852.0, "nmi", "nmi sm seemeile seemeilen"),
    ('g', 0.001, "mg", "mg milligramm milligram"),
    ('g', 1.0, "g", "g gramm gram grams"),
    ('g', 1000.0, "kg", "kg kilo kilos kilogramm kilogram kilograms"),
    ('g', 1e6, "t", "t tonne tonnen tonnes"),
    ('g', 453.59237, "lb", "lb lbs pound pounds"),
    ('g', 500.0, "Pfund (500 g)", "pfund pfd"),
    ('g', 28.349523125, "oz", "oz unze unzen ounce ounces"),
    ('b', 1.0, "B", "b byte bytes"),
    ('b', 1024.0, "KB", "kb kib kilobyte"),
    ('b', 1048576.0, "MB", "mb mib megabyte"),
    ('b', 1073741824.0, "GB", "gb gib gigabyte"),
    ('b', 1099511627776.0, "TB", "tb tib terabyte"),
    ('v', 1.0, "km/h", "km/h kmh kph"),
    ('v', 3.6, "m/s", "m/s"),
    ('v', 1.609344, "mph", "mph"),
    ('v', 1.852, "kn", "kn knoten knots"),
    ('z', 0.001, "ms", "ms millisekunde millisekunden milliseconds"),
    ('z', 1.0, "s", "s sek sekunde sekunden sec second seconds"),
    ('z', 60.0, "min", "min minute minuten minutes"),
    ('z', 3600.0, "h", "h std stunde stunden hour hours"),
    ('z', 86400.0, "d", "d tag tage tagen day days"),
    ('z', 604800.0, "w", "w woche wochen week weeks"),
    ('i', 0.001, "ml", "ml milliliter"),
    ('i', 0.01, "cl", "cl zentiliter centiliter"),
    ('i', 1.0, "l", "l liter litre liters litres"),
    ('i', 1000.0, "m³", "m³ m3 kubikmeter"),
    ('i', 3.785411784, "gal", "gal gallone gallonen gallon gallons"),
    ('a', 1.0, "m²", "m² m2 qm quadratmeter"),
    ('a', 10000.0, "ha", "ha hektar hectare hectares"),
    ('a', 1e6, "km²", "km² km2 qkm quadratkilometer"),
    ('a', 0.09290304, "ft²", "ft² ft2 sqft"),
    ('a', 4046.8564224, "ac", "ac acre acres"),
    ('e', 4.184, "kcal", "kcal kalorien calories"),
    ('e', 1.0, "kJ", "kj kilojoule"),
    ('e', 3600.0, "kWh", "kwh kilowattstunde kilowattstunden"),
    ('p', 1.0, "kW", "kw kilowatt"),
    ('p', 0.73549875, "PS", "ps"),
    ('p', 0.745699872, "hp", "hp"),
    ('d', 1.0, "bar", "bar"),
    ('d', 0.0689475729, "psi", "psi"),
    ('d', 0.001, "hPa", "hpa mbar"),
    ('t', 0.0, "°C", "°c c celsius grad"),
    ('t', 1.0, "°F", "°f f fahrenheit"),
    ('t', 2.0, "K", "k kelvin"),
];
/// What a unit conversion found out.
#[derive(Debug, PartialEq)]
pub struct Converted {
    pub value: String,
    pub unit: &'static str,
    pub from: String,
    /// sizes of files, which Windows counts by 1024
    pub bytes: bool,
}
/// "5 km in meilen", "20 zoll in cm", "100 °f to c".
pub fn convert(s: &str) -> Option<Converted> {
    let s = s.trim().trim_end_matches(['=', '?']).trim_end().to_lowercase();
    if s.len() > 80 {
        return None;
    }
    let find = |n: &str| UNITS.iter().find(|u| u.3.split(' ').any(|w| w == n));
    // the last one parts them: "5 in in cm"
    let (l, r) = [" in ", " to ", " nach ", " als ", "->", "→"].iter().filter_map(|w| s.rsplit_once(w)).find(|(_, r)| find(r.trim()).is_some())?;
    let (l, minus) = match l.trim().strip_prefix(['-', '−']) {
        Some(r) => (r.trim_start(), true),
        None => (l.trim(), false),
    };
    let n = l.find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').unwrap_or(l.len());
    let (v, a, b) = (number(&l[..n], util::german())?, find(l[n..].trim())?, find(r.trim())?);
    // only a temperature lies below nothing
    if a.0 != b.0 || minus && a.0 != 't' {
        return None;
    }
    let v = if minus { -v } else { v };
    let x = if a.0 == 't' {
        let k = match a.1 as u8 { 0 => v + 273.15, 1 => (v + 459.67) / 1.8, _ => v };
        if k < 0.0 {
            return None;
        }
        match b.1 as u8 { 0 => k - 273.15, 1 => k * 1.8 - 459.67, _ => k }
    } else {
        v * a.1 / b.1
    };
    if !x.is_finite() {
        return None;
    }
    let to = |n: i32| {
        let d = 10f64.powi(if x == 0.0 { 0 } else { (n - x.abs().log10().floor() as i32).clamp(0, 15) });
        if (x * d).is_finite() { (x * d).round() / d } else { x }
    };
    // one that ends soon stays exact; of the others seven digits say enough
    let (all, short) = (to(11), (x * 1e4).round() / 1e4);
    let x = if all == short { all } else { to(6) };
    Some(Converted { value: show_number(x), unit: b.2, from: format!("{} {}", show_number(v), a.2), bytes: a.0 == 'b' })
}

// ---------------------------------------------------------------- shortcuts to web sites

/// Letters after "!", name, address; the searched text goes to the end or to %s.
pub const BANGS: &[(&str, &str, &str)] = &[
    ("g", "Google", "https://www.google.com/search?q="),
    ("d", "DuckDuckGo", "https://duckduckgo.com/?q="),
    ("b", "Bing", "https://www.bing.com/search?q="),
    ("w", "Wikipedia", "https://%l.wikipedia.org/w/index.php?search="),
    ("yt", "YouTube", "https://www.youtube.com/results?search_query="),
    ("m", "Google Maps", "https://www.google.com/maps/search/"),
    ("i", "Google Bilder", "https://www.google.com/search?udm=2&q="),
    ("a", "Amazon", "https://www.amazon.%t/s?k="),
    ("e", "eBay", "https://www.ebay.%t/sch/i.html?_nkw="),
    ("gh", "GitHub", "https://github.com/search?type=repositories&q="),
    ("r", "Reddit", "https://www.reddit.com/search/?q="),
    ("imdb", "IMDb", "https://www.imdb.com/find/?q="),
    ("st", "Steam", "https://store.steampowered.com/search/?term="),
    ("t", "DeepL", "https://www.deepl.com/translator#auto/%l/"),
];
/// "!yt cats" → ("YouTube", address). Without a text the site's own page.
/// `own` are the user's; they come first.
pub fn bang(s: &str, own: &[crate::cfg::Bang]) -> Option<(String, String)> {
    let (k, q) = s.trim().strip_prefix('!')?.split_once(' ').unwrap_or((s.trim().strip_prefix('!')?, ""));
    if let Some(b) = own.iter().find(|b| !b.key.is_empty() && b.key.to_lowercase() == k.to_lowercase() && !b.url.trim().is_empty()) {
        let u = address(&b.url);
        let n = site_name(&u);
        if q.trim().is_empty() {
            return Some((n, home(&u)));
        }
        let e = encode(q);
        return Some((n, if u.contains("%s") { u.replace("%s", &e) } else { format!("{u}{e}") }));
    }
    let (_, n, u) = BANGS.iter().find(|b| b.0.eq_ignore_ascii_case(k))?;
    let german = util::german();
    let u = u.replace("%l", if german { "de" } else { "en" }).replace("%t", if german { "de" } else { "com" });
    let n = if *n == "Google Bilder" && !german { "Google Images" } else { n };
    if q.trim().is_empty() {
        return Some((n.into(), home(&u)));
    }
    Some((n.into(), format!("{u}{}", encode(q))))
}
/// An address as typed, with https in front if nothing is. Only web addresses, never a program.
fn address(u: &str) -> String {
    let u = u.trim();
    let low = u.to_ascii_lowercase();
    if low.starts_with("https://") || low.starts_with("http://") { u.into() } else { format!("https://{u}") }
}
/// The page a site begins with.
fn home(u: &str) -> String {
    let from = u.find("://").map_or(0, |i| i + 3);
    match u[from..].find(['/', '?', '#']) {
        Some(i) if u[from + i..].starts_with('/') => u[..from + i + 1].into(),
        Some(i) => u[..from + i].into(),
        None => u.into(),
    }
}
/// "https://www.example.org/x" → "example.org"
pub fn site_name(u: &str) -> String {
    let u = address(u);
    let h = home(&u);
    let h = &h[h.find("://").map_or(0, |i| i + 3)..];
    h.trim_end_matches('/').trim_start_matches("www.").to_string()
}

// ---------------------------------------------------------------- conditions for files

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Filter {
    ext: Vec<String>,
    dirs: bool,
    min: Option<u64>,
    max: Option<u64>,
    since: Option<u64>,
    until: Option<u64>,
}
const KINDS: &[(&str, &str)] = &[
    ("bild bilder foto fotos picture pictures image images", "jpg jpeg png gif bmp webp heic avif tif tiff svg raw cr2 nef dng"),
    ("video videos film filme movie movies", "mp4 mkv avi mov wmv webm m4v mpg mpeg ts"),
    ("musik audio music song songs", "mp3 flac wav ogg opus m4a aac wma"),
    ("dokument dokumente document documents doc", "pdf doc docx odt rtf txt md xls xlsx ods csv ppt pptx odp epub"),
    ("archiv archive archives zip", "zip 7z rar tar gz xz iso"),
    ("programm programme program programs app", "exe msi lnk bat cmd ps1 appx msix"),
];
impl Filter {
    fn fits(&self, f: &File) -> bool {
        if self.dirs != f.dir && (self.dirs || !self.ext.is_empty() || self.min.is_some() || self.max.is_some()) {
            return false;
        }
        (self.ext.is_empty() || f.key.rsplit_once('.').is_some_and(|(_, e)| self.ext.iter().any(|x| x == e))) && self.min.is_none_or(|m| f.size >= m) && self.max.is_none_or(|m| f.size <= m) && self.since.is_none_or(|s| f.changed >= s) && self.until.is_none_or(|u| f.changed < u)
    }
}
/// Takes "ext:pdf", "art:bild", "größe:>10mb", "geändert:woche" out of the text.
/// `now` and `midnight` are unix seconds. None = no condition in it.
pub fn filter(s: &str, now: u64, midnight: u64) -> Option<(String, Filter)> {
    let (mut f, mut rest, mut any) = (Filter::default(), Vec::new(), false);
    for w in s.split_whitespace() {
        let ok = w.split_once(':').and_then(|(k, v)| {
            let v = util::fold(v);
            match util::fold(k).as_str() {
                "ext" | "typ" | "type" => {
                    let e: Vec<String> = v.split([',', ';']).map(|x| x.trim_start_matches(['.', '*']).to_string()).filter(|x| !x.is_empty()).collect();
                    (!e.is_empty()).then(|| f.ext.extend(e))
                }
                "art" | "kind" => {
                    if ["ordner", "folder", "folders"].contains(&v.as_str()) {
                        f.dirs = true;
                        return Some(());
                    }
                    let k = KINDS.iter().find(|k| k.0.split(' ').any(|x| x == v))?;
                    f.ext.extend(k.1.split(' ').map(String::from));
                    Some(())
                }
                "grosse" | "groesse" | "size" => {
                    let (n, at_most) = if let Some(n) = v.strip_prefix('<') { (n, true) } else { (v.trim_start_matches('>'), false) };
                    let i = n.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(n.len());
                    let k = match &n[i..] {
                        "" | "mb" | "m" => 1u64 << 20,
                        "kb" | "k" => 1 << 10,
                        "gb" | "g" => 1 << 30,
                        "tb" | "t" => 1 << 40,
                        "b" => 1,
                        _ => return None,
                    };
                    let b = (number(&n[..i], util::german())? * k as f64) as u64;
                    if at_most { f.max = Some(b) } else { f.min = Some(b) }
                    Some(())
                }
                "geandert" | "geaendert" | "modified" | "datum" | "date" => {
                    f.since = Some(match v.as_str() {
                        "heute" | "today" => midnight,
                        "gestern" | "yesterday" => self::midnight(midnight.saturating_sub(3600)),
                        "woche" | "week" => now.saturating_sub(7 * 86_400),
                        "monat" | "month" => now.saturating_sub(31 * 86_400),
                        "jahr" | "year" => now.saturating_sub(366 * 86_400),
                        // a year is that year, not so many days
                        v if v.len() == 4 && v.parse().is_ok_and(|y: u64| (1980..2100).contains(&y)) => {
                            let y: u64 = v.parse().ok()?;
                            f.until = Some(new_year(y + 1));
                            new_year(y)
                        }
                        v => now.saturating_sub(v.trim_end_matches(['d', 't']).parse::<u32>().ok()? as u64 * 86_400),
                    });
                    Some(())
                }
                _ => None,
            }
        });
        match ok {
            Some(()) => any = true,
            None => rest.push(w),
        }
    }
    any.then(|| (rest.join(" "), f))
}
/// When a year begins here.
fn new_year(y: u64) -> u64 {
    let days = 365 * (y - 1970) + (y - 1969) / 4 - (y - 1901) / 100 + (y - 1601) / 400;
    midnight(days * 86_400 + 43_200)
}
/// When the local day of `t` began.
pub fn midnight(t: u64) -> u64 {
    day_at(t, 0, 0).unwrap_or(t)
}
/// This time of the local day `t` lies in.
pub fn day_at(t: u64, h: u32, m: u32) -> Option<u64> {
    at_in(None, t, h, m)
}
/// The local time as minutes of the day.
pub fn minute_of_day() -> u32 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    t.wHour as u32 * 60 + t.wMinute as u32
}
#[cfg(test)]
pub fn minute_of(t: u64) -> u32 {
    (0..1440).rev().find(|m| day_at(t, m / 60, m % 60).unwrap() <= t).unwrap()
}
pub type Zone = Option<*const windows::Win32::System::Time::TIME_ZONE_INFORMATION>;
#[cfg(test)]
fn midnight_in(zone: Zone, t: u64) -> Option<u64> {
    at_in(zone, t, 0, 0)
}
/// How many seconds the clock on the wall is ahead at that time.
pub fn ahead(zone: Zone, t: u64) -> Option<i64> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::*;
    let v = t.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
    let f = FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 };
    let (mut utc, mut here, mut g) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        FileTimeToSystemTime(&f, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(zone, &utc, &mut here).ok()?;
        SystemTimeToFileTime(&here, &mut g).ok()?;
    }
    Some((((g.dwHighDateTime as u64) << 32 | g.dwLowDateTime as u64) / 10_000_000) as i64 - (v / 10_000_000) as i64)
}
fn at_in(zone: Zone, t: u64, h: u32, m: u32) -> Option<u64> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::*;
    let v = t.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
    let mut f = FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&f, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(zone, &utc, &mut here).ok()?;
        (here.wHour, here.wMinute, here.wSecond, here.wMilliseconds) = (h as u16, m as u16, 0, 0);
        TzSpecificLocalTimeToSystemTime(zone, &here, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut f).ok()?;
    }
    (((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000_000).checked_sub(11_644_473_600)
}

// ---------------------------------------------------------------- commands

/// Text that is a command itself: an address, a path, "cmd", "ipconfig /all".
pub fn command(s: &str) -> Option<(String, String)> {
    let s = s.trim();
    if s.len() < 2 || s.len() > 1000 {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") || low.starts_with("shell:") || low.starts_with("ms-settings:") {
        return Some((s.into(), String::new()));
    }
    let whole = util::expand(s.trim_matches('"'));
    let b = whole.as_bytes();
    // drives only: a network name would be looked up on every key
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        return (util::is_remote(&whole) || Path::new(&whole).exists()).then_some((whole, String::new()));
    }
    if whole.starts_with(r"\\") && whole.len() > 4 {
        return Some((whole, String::new()));
    }
    let (file, args) = s.split_once(' ').unwrap_or((s, ""));
    if file.contains(['\\', '/', ':']) || file.contains("..") {
        return None;
    }
    on_path(file).map(|p| (p, args.trim().to_string()))
}
thread_local!(static DIRS: std::cell::RefCell<(std::ffi::OsString, Vec<String>)> = Default::default());
/// The folders of PATH that can be asked on every key: none on the network.
fn path_dirs<R>(f: impl FnOnce(&[String]) -> R) -> R {
    let now = std::env::var_os("PATH").unwrap_or_default();
    DIRS.with_borrow_mut(|d| {
        if d.0 != now || d.1.is_empty() {
            let all = format!(r"%windir%\System32;%windir%;{}", now.to_string_lossy());
            d.1 = all.split(';').map(|p| util::expand(p.trim().trim_matches('"'))).filter(|p| Path::new(p).is_absolute() && !util::is_remote(p)).collect();
            d.0 = now;
        }
        f(&d.1)
    })
}
/// Programs of these folders are tools, not something with files of its own around it.
pub fn in_path(dir: &Path) -> bool {
    let d = dir.to_string_lossy();
    path_dirs(|v| v.iter().any(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(d.trim_end_matches('\\'))))
}
/// Looks through some dozens of folders. While more words are typed behind it, or files come in, the
/// last answer does.
fn on_path(name: &str) -> Option<String> {
    type Last = Option<(String, std::time::Instant, Option<String>)>;
    thread_local!(static LAST: std::cell::RefCell<Last> = const { std::cell::RefCell::new(None) });
    if let Some(p) = LAST.with_borrow(|l| l.as_ref().filter(|l| l.0 == name && l.1.elapsed().as_secs() < 5).map(|l| l.2.clone())) {
        return p;
    }
    let p = look_on_path(name);
    LAST.set(Some((name.into(), std::time::Instant::now(), p.clone())));
    p
}
fn look_on_path(name: &str) -> Option<String> {
    let dirs = util::wide(&path_dirs(|v| v.join(";")));
    let mut b = vec![0u16; 1024];
    let n = util::wide(name);
    for ext in [".exe", ".msc", ".cpl", ".cmd", ".bat"] {
        let e = util::wide(ext);
        let l = unsafe { windows::Win32::Storage::FileSystem::SearchPathW(PCWSTR(dirs.as_ptr()), PCWSTR(n.as_ptr()), PCWSTR(e.as_ptr()), Some(&mut b), None) } as usize;
        if l > 0 && l < b.len() {
            let p = util::from_wide(&b);
            // without its ending the name alone may be a file of another kind
            if [".exe", ".msc", ".cpl", ".cmd", ".bat"].iter().any(|e| p.to_ascii_lowercase().ends_with(e)) && Path::new(&p).parent() != std::env::current_dir().ok().as_deref() {
                return Some(p);
            }
        }
    }
    None
}

fn encode(q: &str) -> String {
    let mut enc = String::new();
    for b in q.trim().bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => enc.push(b as char),
            _ => enc.push_str(&format!("%{b:02X}")),
        }
    }
    enc
}
pub fn web(e: Engine, q: &str) -> String {
    let enc = encode(q);
    let base = match e {
        Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
        Engine::Google => "https://www.google.com/search?q=",
        Engine::Bing => "https://www.bing.com/search?q=",
        Engine::Startpage => "https://www.startpage.com/do/search?q=",
        Engine::Ecosia => "https://www.ecosia.org/search?q=",
    };
    format!("{base}{enc}")
}
pub fn engine_name(e: Engine) -> &'static str {
    ["DuckDuckGo", "Google", "Bing", "Startpage", "Ecosia"][Engine::ALL.iter().position(|x| *x == e).unwrap_or(0)]
}

// ---------------------------------------------------------------- Windows settings

/// The names of `SETTINGS` prepared for searching: German, English, and everything about it.
pub fn setting_keys() -> &'static [[String; 3]] {
    static KEYS: std::sync::OnceLock<Vec<[String; 3]>> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| SETTINGS.iter().map(|(_, de, en, more)| [util::fold(de), util::fold(en), util::fold(&format!("{de} {en} {more}"))]).collect())
}
/// Address, German, English, further words.
pub const SETTINGS: &[(&str, &str, &str, &str)] = &[
    ("display", "Anzeige", "Display", "bildschirm monitor auflösung skalierung resolution screen scale"),
    ("nightlight", "Nachtmodus", "Night light", "blaulicht blue light"),
    ("display-advancedgraphics", "Grafik", "Graphics", "gpu grafikkarte hags"),
    ("sound", "Sound", "Sound", "ton lautstärke lautsprecher mikrofon audio volume speaker microphone"),
    ("apps-volume", "Lautstärkemixer", "Volume mixer", "ton audio"),
    ("notifications", "Benachrichtigungen", "Notifications", "meldungen nicht stören do not disturb"),
    ("quiethours", "Fokus", "Focus", "konzentration nicht stören"),
    ("powersleep", "Netzbetrieb und Energiesparen", "Power & sleep", "strom akku energie standby battery ruhezustand"),
    ("batterysaver", "Akku", "Battery", "strom energie"),
    ("storagesense", "Speicher", "Storage", "festplatte platz ssd disk space aufräumen"),
    ("multitasking", "Multitasking", "Multitasking", "fenster andocken snap desktops"),
    ("project", "Projizieren auf diesen PC", "Projecting to this PC", "miracast"),
    ("clipboard", "Zwischenablage", "Clipboard", "kopieren copy verlauf"),
    ("remotedesktop", "Remotedesktop", "Remote Desktop", "rdp fernzugriff"),
    ("about", "Info", "About", "pc name system version ram prozessor gerät"),
    ("bluetooth", "Bluetooth und Geräte", "Bluetooth & devices", "kopfhörer headset"),
    ("printers", "Drucker und Scanner", "Printers & scanners", "printer scan"),
    ("mousetouchpad", "Maus", "Mouse", "zeiger scrollen"),
    ("devices-touchpad", "Touchpad", "Touchpad", "gesten"),
    ("typing", "Eingabe", "Typing", "tastatur keyboard rechtschreibung"),
    ("autoplay", "Automatische Wiedergabe", "AutoPlay", "usb stick"),
    ("usb", "USB", "USB", ""),
    ("network-status", "Netzwerk und Internet", "Network & internet", "lan ip"),
    ("network-wifi", "WLAN", "Wi-Fi", "wifi funk wlan"),
    ("network-ethernet", "Ethernet", "Ethernet", "lan kabel ip adresse"),
    ("network-vpn", "VPN", "VPN", ""),
    ("network-mobilehotspot", "Mobiler Hotspot", "Mobile hotspot", "tethering"),
    ("network-airplanemode", "Flugzeugmodus", "Airplane mode", ""),
    ("network-proxy", "Proxy", "Proxy", ""),
    ("network-advancedsettings", "Erweiterte Netzwerkeinstellungen", "Advanced network settings", "adapter dns"),
    ("personalization", "Personalisierung", "Personalization", "design aussehen look"),
    ("personalization-background", "Hintergrund", "Background", "wallpaper bild desktop"),
    ("personalization-colors", "Farben", "Colors", "dunkel hell akzent dark light accent transparenz"),
    ("themes", "Designs", "Themes", "desktopsymbole mauszeiger"),
    ("lockscreen", "Sperrbildschirm", "Lock screen", "bildschirmschoner"),
    ("personalization-start", "Start", "Start", "startmenü"),
    ("taskbar", "Taskleiste", "Taskbar", "symbole infobereich"),
    ("fonts", "Schriftarten", "Fonts", "schrift font"),
    ("appsfeatures", "Installierte Apps", "Installed apps", "deinstallieren programme uninstall entfernen"),
    ("defaultapps", "Standard-Apps", "Default apps", "browser öffnen mit"),
    ("optionalfeatures", "Optionale Features", "Optional features", "windows funktionen"),
    ("startupapps", "Autostart", "Startup apps", "autostart systemstart"),
    ("yourinfo", "Ihre Infos", "Your info", "konto bild benutzer account"),
    ("emailandaccounts", "E-Mail und Konten", "Email & accounts", "mail"),
    ("signinoptions", "Anmeldeoptionen", "Sign-in options", "kennwort passwort pin hello fingerabdruck password"),
    ("otherusers", "Andere Benutzer", "Other users", "konto familie account"),
    ("backup", "Windows-Sicherung", "Windows Backup", "onedrive"),
    ("dateandtime", "Datum und Uhrzeit", "Date & time", "uhr zeitzone clock"),
    ("regionlanguage", "Sprache und Region", "Language & region", "tastaturlayout keyboard"),
    ("speech", "Spracherkennung", "Speech", "sprechen"),
    ("gaming-gamebar", "Game Bar", "Game Bar", "xbox spiele"),
    ("gaming-gamemode", "Spielmodus", "Game Mode", "spiele"),
    ("easeofaccess-display", "Textgröße", "Text size", "schrift barrierefreiheit"),
    ("easeofaccess-visualeffects", "Visuelle Effekte", "Visual effects", "animationen transparenz bildlaufleisten"),
    ("easeofaccess-mousepointer", "Mauszeiger", "Mouse pointer", "cursor"),
    ("easeofaccess-magnifier", "Bildschirmlupe", "Magnifier", "zoom vergrößern"),
    ("easeofaccess-highcontrast", "Kontrastdesigns", "Contrast themes", "hoher kontrast"),
    ("easeofaccess-narrator", "Sprachausgabe", "Narrator", "vorlesen"),
    ("easeofaccess-keyboard", "Tastatur", "Keyboard", "einrastfunktion sticky keys"),
    ("privacy", "Datenschutz und Sicherheit", "Privacy & security", "berechtigungen"),
    ("privacy-location", "Standort", "Location", "gps ortung"),
    ("privacy-webcam", "Kamera", "Camera", "webcam datenschutz"),
    ("privacy-microphone", "Mikrofon", "Microphone", "datenschutz"),
    ("windowsdefender", "Windows-Sicherheit", "Windows Security", "virus defender firewall antivirus"),
    ("developers", "Für Entwickler", "For developers", "entwicklermodus sudo"),
    ("findmydevice", "Mein Gerät suchen", "Find my device", ""),
    ("windowsupdate", "Windows Update", "Windows Update", "aktualisieren patch"),
    ("windowsupdate-history", "Updateverlauf", "Update history", "installierte updates"),
    ("recovery", "Wiederherstellung", "Recovery", "zurücksetzen reset bios uefi neustart"),
    ("activation", "Aktivierung", "Activation", "lizenz key schlüssel"),
    ("troubleshoot", "Problembehandlung", "Troubleshoot", "fehler reparieren"),
];

/// A control panel task ("Umgebungsvariablen bearbeiten"), as the shell lists it.
#[derive(Clone)]
pub struct Task {
    pub name: String,
    pub key: String,
    pub id: Vec<u8>,
}

/// About 200 tasks in Windows' language, read once.
pub fn tasks() -> Vec<Task> {
    let mut out: Vec<Task> = Vec::new();
    unsafe {
        let Ok(f) = crate::apps::item("shell:::{ED7BA470-8E54-465E-825C-99712043E01C}") else { return out };
        let Ok(e) = f.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        while out.len() < 600 {
            let mut got = [None];
            let mut n = 0;
            if e.Next(&mut got, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(i) = got[0].take() else { continue };
            let name = crate::apps::display_name(&i);
            let Ok(p) = i.cast::<IUnknownItem>().map_err(|_| ()).and_then(|u| SHGetIDListFromObject(&u).map_err(|_| ())) else { continue };
            let len = ILGetSize(Some(p)) as usize;
            if !name.is_empty() && len > 2 && !out.iter().any(|t| t.name == name) {
                out.push(Task { key: util::fold(&name), name, id: std::slice::from_raw_parts(p as *const u8, len).to_vec() });
            }
            CoTaskMemFree(Some(p as *const _));
        }
    }
    out
}
type IUnknownItem = windows::core::IUnknown;

// ---------------------------------------------------------------- files

pub struct File {
    pub path: PathBuf,
    pub key: String,
    pub dir: bool,
    pub size: u64,
    /// last change, unix seconds
    pub changed: u64,
}

#[derive(Default)]
pub struct Files {
    pub list: Vec<File>,
    pub complete: bool,
    pub full: bool,
    /// folders that do not answer
    pub lost: Vec<String>,
}

pub const MAX_FILES: usize = 150_000;

pub struct Finder {
    pub files: Arc<Mutex<Files>>,
    /// raised to stop the running collection
    turn: Arc<AtomicU32>,
    pub active: bool,
}

impl Finder {
    pub fn new() -> Finder {
        Finder { files: Default::default(), turn: Default::default(), active: false }
    }
    pub fn start(&mut self, folders: Vec<PathBuf>, hwnd: HWND, msg: u32) {
        if self.active {
            return;
        }
        self.active = true;
        let my = self.turn.fetch_add(1, Ordering::SeqCst) + 1;
        let (turn, files, h) = (self.turn.clone(), self.files.clone(), hwnd.0 as isize);
        let go = move || {
            unsafe {
                // whatever else runs comes first
                use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let mut left = MAX_FILES;
            let mut batch = Vec::new();
            let mut last = std::time::Instant::now();
            // folders in width first: what lies near the top is what people look
            // for, and those of another computer after all others: it may be off, and that takes its time
            let (far, near): (Vec<PathBuf>, Vec<PathBuf>) = folders.into_iter().partition(|f| util::is_remote(&f.to_string_lossy()));
            let mut seen = std::collections::HashSet::new();
            let deliver = |batch: &mut Vec<File>, complete: bool, full: bool| {
                let mut g = files.lock().unwrap();
                if turn.load(Ordering::SeqCst) != my {
                    return false;
                }
                g.list.append(batch);
                g.complete = complete;
                g.full = full;
                drop(g);
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(0), LPARAM(0));
                }
                true
            };
            let all = [near, far].map(|v| v.into_iter().map(|f| (f, 0)).collect::<Vec<(PathBuf, u32)>>());
            for (n, mut level) in all.into_iter().enumerate() {
                if n > 0 && !level.is_empty() && !batch.is_empty() && !deliver(&mut batch, false, false) {
                    return;
                }
                while !level.is_empty() && left > 0 {
                    let mut next = Vec::new();
                    for (d, depth) in level {
                        if turn.load(Ordering::SeqCst) != my {
                            return;
                        }
                        if !seen.insert(d.to_string_lossy().to_lowercase()) {
                            continue;
                        }
                        let rd = match std::fs::read_dir(&d) {
                            Ok(rd) => rd,
                            Err(e) => {
                                // what was asked for and does not answer is named
                                if depth == 0 && crate::apps::passing(&e, &d) {
                                    let n = d.file_name().unwrap_or(d.as_os_str()).to_string_lossy().into_owned();
                                    // (it may have taken so long that the next search has begun)
                                    let mut g = files.lock().unwrap();
                                    if turn.load(Ordering::SeqCst) != my {
                                        return;
                                    }
                                    g.lost.push(n);
                                }
                                continue;
                            }
                        };
                        for e in rd.flatten() {
                            use std::os::windows::fs::MetadataExt;
                            let Ok(m) = e.metadata() else { continue };
                            let a = m.file_attributes();
                            // hidden and system files; links and junctions lead in circles
                            // (OneDrive's placeholders are reparse points too, but no links)
                            if a & 0x6 != 0 || e.file_type().is_ok_and(|t| t.is_symlink()) {
                                continue;
                            }
                            let n = e.file_name().to_string_lossy().into_owned();
                            if m.is_dir() {
                                if n.starts_with('.') || n == "node_modules" || n == "__pycache__" || n == "target" || n == "obj" {
                                    continue;
                                }
                                if depth < 12 {
                                    next.push((e.path(), depth + 1));
                                }
                            }
                            batch.push(File { path: e.path(), key: util::fold(&n), dir: m.is_dir(), size: m.file_size(), changed: (m.last_write_time() / 10_000_000).saturating_sub(11_644_473_600) });
                            left -= 1;
                            if left == 0 {
                                break;
                            }
                        }
                        if left == 0 {
                            break;
                        }
                        if last.elapsed().as_millis() > 150 && !batch.is_empty() {
                            last = std::time::Instant::now();
                            if !deliver(&mut batch, false, false) {
                                return;
                            }
                        }
                    }
                    level = next;
                }
            }
            deliver(&mut batch, true, left == 0);
        };
        if let Err(e) = std::thread::Builder::new().name("files".into()).spawn(go) {
            util::log(&format!("files: {e}"));
        }
    }
    /// Stops collecting and gives the memory back.
    pub fn stop(&mut self) {
        if self.active {
            self.active = false;
            self.turn.fetch_add(1, Ordering::SeqCst);
            *self.files.lock().unwrap() = Files::default();
        }
    }
    /// The best hits: (path, is a folder). With conditions and no words, the newest come first.
    pub fn best(&self, query: &str, f: Option<&Filter>, max: usize) -> Vec<(PathBuf, bool)> {
        let g = self.files.lock().unwrap();
        let bare = query.trim().is_empty();
        let mut v: Vec<(i32, usize, &File)> = g.list.iter().enumerate().filter(|(_, x)| f.is_none_or(|f| f.fits(x))).filter_map(|(i, x)| Some((if bare && f.is_some() { 0 } else { file_score(query, &x.key)? }, i, x))).collect();
        let order = |a: &(i32, usize, &File), b: &(i32, usize, &File)| b.0.cmp(&a.0).then_with(|| if bare { b.2.changed.cmp(&a.2.changed) } else { std::cmp::Ordering::Equal }).then(a.1.cmp(&b.1));
        // of a hundred thousand only the first few need their order
        if max > 0 && v.len() > max {
            v.select_nth_unstable_by(max - 1, order);
            v.truncate(max);
        }
        v.sort_by(order);
        v.into_iter().take(max).map(|(_, _, f)| (f.path.clone(), f.dir)).collect()
    }
}

/// Files need the words as they are: guessing among 100,000 names finds only noise.
fn file_score(q: &str, key: &str) -> Option<i32> {
    let mut sum = 0;
    for w in q.split_whitespace() {
        let i = key.find(w)?;
        sum += if i == 0 { 100 } else if !key[..i].chars().next_back().is_some_and(char::is_alphanumeric) { 80 } else { 40 };
    }
    (sum > 0).then(|| sum * 4 - (key.chars().count() as i32).min(100))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn best<'a>(q: &str, names: &[&'a str]) -> Vec<&'a str> {
        let mut v: Vec<(i32, &str)> = names.iter().filter_map(|n| score(&util::fold(q), &util::fold(n)).map(|s| (s, *n))).collect();
        v.sort_by_key(|x| -x.0);
        v.into_iter().map(|x| x.1).collect()
    }
    #[test]
    fn ranking() {
        let n = ["Notepad++", "Editor", "Visual Studio Code", "Visual Studio Installer", "VLC media player", "Paint", "Größenrechner", "Rechner"];
        assert_eq!(best("rechner", &n), ["Rechner", "Größenrechner"]);
        assert_eq!(best("vsc", &n)[0], "Visual Studio Code");
        assert_eq!(best("studio vis", &n).len(), 2);
        assert_eq!(best("notpad", &n)[0], "Notepad++");
        assert_eq!(best("rehcner", &n)[0], "Rechner");
        assert_eq!(best("gross", &n), ["Größenrechner"]);
        assert!(best("xyz", &n).is_empty());
        assert_eq!(best("paint", &["Paint", "Paint.NET", "Repaint"]), ["Paint", "Paint.NET", "Repaint"]);
    }
    #[test]
    fn odd_queries_do_not_crash() {
        for q in ["ä", "ß", "🎉🎉🎉", "a🎉b", "   ", "\u{307}\u{307}\u{307}", "日本語x"] {
            for k in ["ärger", "🎉🎉 party", "", "日本語", "abc"] {
                let _ = score(&util::fold(q), &util::fold(k));
                let _ = file_score(&util::fold(q), &util::fold(k));
            }
        }
    }
    #[test]
    fn sums() {
        for (s, v) in [("1+2*3", 7.0), ("(1+2)*3", 9.0), ("12,5*2", 25.0), ("1.234,5+0", 1234.5), ("1.234.567+0", 1234567.0), ("-2^2", -4.0), ("2^-1", 0.5), ("200+10%", 220.0), ("200*10%", 20.0), ("50%*4", 2.0), ("10/4=", 2.5), ("3x4", 12.0), ("2 - -3", 5.0), ("0,1+0,2", 0.3)] {
            let r = calc(s).unwrap_or_else(|| panic!("{s}"));
            assert!((r - v).abs() < 1e-9, "{s} = {r}");
        }
        for s in ["7-zip", "2024", "c++", "1/0", "", "+", "5+", "(1+2", "1+2)", "a+b", "-5", ",+,"] {
            assert_eq!(calc(s), None, "{s}");
        }
        assert_eq!(calc(&("(".repeat(150) + "1+1")), None);
        assert_eq!(calc(&("2".to_string() + &"^-1".repeat(60))).is_some(), calc(&("2".to_string() + &"^-1".repeat(60))).is_some());
        util::set_german(true);
        assert_eq!((calc("1.000*3"), calc("0.125*8"), calc("1.5*2")), (Some(3000.0), Some(1.0), Some(3.0)));
        assert_eq!((show_number(0.1 + 0.2), show_number(1e6), show_number(-0.0)), ("0,3".into(), "1000000".into(), "0".into()));
    }
    #[test]
    fn commands() {
        assert!(command("cmd").unwrap().0.to_lowercase().ends_with("cmd.exe"));
        assert_eq!(command("ipconfig /all").unwrap().1, "/all");
        assert!(command(r"%windir%\explorer.exe").is_some() && command(r"C:\gibt es nicht").is_none());
        assert!(command("https://example.org").is_some() && command("no such thing").is_none());
        assert_eq!(web(Engine::DuckDuckGo, "a b&ü"), "https://duckduckgo.com/?q=a%20b%26%C3%BC");
    }
    #[test]
    fn conditions() {
        let f = |s| filter(s, 1_000_000_000, 999_990_000);
        assert_eq!(f("rechnung 12:30 c:"), None);
        assert_eq!(f("ext: größe:x art:quatsch geändert:nie"), None);
        let (q, x) = f("urlaub Art:Bild größe:<2,5mb geändert:woche").unwrap();
        assert_eq!((q.as_str(), x.max, x.since), ("urlaub", Some(2_621_440), Some(1_000_000_000 - 7 * 86_400)));
        assert!(x.ext.iter().any(|e| e == "jpg"));
        assert_eq!(f("modified:3d").unwrap().1.since, Some(1_000_000_000 - 3 * 86_400));
        assert_eq!(f("geändert:heute").unwrap().1.since, Some(999_990_000));
        // thousands as in a sum, and the largest and smallest sizes
        let min = |s| f(s).unwrap().1.min;
        assert_eq!((min("size:>2tb"), min("größe:100b"), min(if util::german() { "größe:>1.000mb" } else { "size:>1,000mb" })), (Some(2 << 40), Some(100), Some(1000 << 20)));
        // a year, not as many days
        let y = f("datum:2024").unwrap().1;
        let at = |t: Option<u64>| (day_at(t.unwrap(), 0, 0), ((t.unwrap() + 43_200) / 86_400) as i64);
        assert_eq!((at(y.since), at(y.until)), ((y.since, 19_723), (y.until, 20_089)));
        let file = |changed| File { path: PathBuf::new(), key: String::new(), dir: false, size: 0, changed };
        assert!(y.fits(&file(y.since.unwrap())) && !y.fits(&file(y.until.unwrap())) && !y.fits(&file(y.since.unwrap() - 1)));
        assert_eq!([1980, 2001, 2100].map(|y| (new_year(y) + 43_200) / 86_400), [3652, 11_323, 47_482]);
        assert_eq!(f("datum:30").unwrap().1.until, None);
    }
    #[test]
    fn web_shortcuts() {
        let own = [crate::cfg::Bang { key: "yt".into(), url: "example.org/s?q=%s&x=1".into() }, crate::cfg::Bang { key: "ö".into(), url: "http://www.Test.de?q=".into() }, Default::default()];
        let two = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(bang("!yt a b", &own), two("example.org", "https://example.org/s?q=a%20b&x=1"));
        assert_eq!((bang("!YT", &own), bang("!Ö ä", &own), bang("!ö", &own)), (two("example.org", "https://example.org/"), two("Test.de", "http://www.Test.de?q=%C3%A4"), two("Test.de", "http://www.Test.de")));
        let bang = |s: &str| super::bang(s, &[]);
        assert_eq!(bang("!yt a b"), two("YouTube", "https://www.youtube.com/results?search_query=a%20b"));
        assert_eq!(bang("!gh"), two("GitHub", "https://github.com/"));
        assert!(bang("!w x").unwrap().1.contains(".wikipedia.org/") && !bang("!w x").unwrap().1.contains('%'));
        assert_eq!((bang("!nix da"), bang("yt a"), bang("!")), (None, None, None));
        for b in BANGS {
            assert!(bang(&format!("!{}", b.0)).unwrap().1.starts_with("https://") && b.0.chars().all(|c| c.is_ascii_lowercase()));
        }
    }
    #[test]
    fn finds_files() {
        let d = std::env::temp_dir().join(format!("gimbo-start-files-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::create_dir_all(d.join("node_modules")).unwrap();
        for f in ["Rechnung 2026.pdf", "a/b/rechnung alt.txt", "node_modules/rechnung.js", "other.txt"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        let mut f = Finder::new();
        let off = format!(r"{}:\weg", ('E'..='Z').rev().find(|c| !Path::new(&format!("{c}:\\")).exists()).unwrap());
        f.start(vec![off.into(), d.join("nie"), d.clone()], HWND::default(), 0);
        for _ in 0..200 {
            if f.files.lock().unwrap().complete {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // one whose drive is gone is named, one never made is just empty
        assert_eq!(f.files.lock().unwrap().lost, ["weg"]);
        let b = f.best("rechnung", None, 10);
        assert_eq!(b.len(), 2, "{b:?}");
        let only = |s: &str| {
            let (q, x) = filter(s, util::unix_now(), midnight(util::unix_now())).unwrap();
            f.best(&q, Some(&x), 10).len()
        };
        assert_eq!((only("rechnung ext:pdf"), only("ext:txt"), only("art:ordner"), only("rechnung size:>1mb"), only("ext:txt modified:heute")), (1, 2, 2, 0, 2));
        f.stop();
        assert!(f.best("rechnung", None, 10).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn control_panel_tasks() {
        std::thread::spawn(|| unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            assert!(tasks().len() > 50);
        })
        .join()
        .unwrap();
    }
    #[test]
    fn numbers_of_both_languages() {
        for (s, de, en) in [("1,000", Some(1.0), Some(1000.0)), ("1.000", Some(1000.0), Some(1.0)), ("0,125", Some(0.125), Some(0.125)), ("1.5", Some(1.5), Some(1.5)), ("1.234.567", Some(1_234_567.0), Some(1_234_567.0)), ("1.234,5", Some(1234.5), Some(1234.5)), ("192.168.1.1", None, None), ("1.2.3", None, None), ("030", None, None), ("0", Some(0.0), Some(0.0)), ("12,5", Some(12.5), Some(12.5))] {
            assert_eq!((number(s, true), number(s, false)), (de, en), "{s}");
        }
        for s in ["0x80070005", "2026-12-31", "030-1234567", "192.168.1.1/24", "192.168.178.100/24", "192.168.178.100:8080", "192.168.178.100-200", "31/12/2026", "12/31/2026", "1/2/2026"] {
            assert_eq!(calc(s), None, "{s}");
        }
        assert_eq!(calc("1.234.567.890*2"), Some(2_469_135_780.0));
        assert_eq!((calc("100/4/5"), calc("10/2/10")), (Some(5.0), Some(0.5)));
        assert_eq!((calc("3x4"), calc("2026-12"), calc("0*3")), (Some(12.0), Some(2014.0), Some(0.0)));
    }
    #[test]
    fn no_leftovers_of_binary_numbers() {
        let show = |v: f64| show_number(v).replace(',', ".");
        assert_eq!((show(1_234_567.1), show(calc("0,1+0,2-0,3").unwrap()), show(1.0 / 3.0), show(0.1 + 0.2)), ("1234567.1".into(), "0".into(), "0.3333333333".into(), "0.3".into()));
        assert_eq!((calc("100,1-100-0,1"), calc("1000000-999999,5")), (Some(0.0), Some(0.5)));
        assert_eq!((show(1e-7), show(123_456_789_012_345.0), show(-2.5), show(1000.0)), ("1e-7".into(), "123456789012345".into(), "-2.5".into(), "1000".into()));
    }
    #[test]
    fn days_begin_at_midnight_even_when_the_clocks_change() {
        use windows::Win32::Foundation::SYSTEMTIME;
        use windows::Win32::System::Time::TIME_ZONE_INFORMATION;
        let on = |m: u16, h: u16| SYSTEMTIME { wMonth: m, wDay: 5, wHour: h, ..Default::default() };
        let z = TIME_ZONE_INFORMATION { Bias: -60, StandardDate: on(10, 3), DaylightDate: on(3, 2), DaylightBias: -60, ..Default::default() };
        let day = |t| midnight_in(Some(&z), t).unwrap();
        // 28 March 2027, 10:00 summer time: the day began at 00:00 winter time
        assert_eq!(day(1_806_220_800), 1_806_188_400);
        // 31 October 2027, 10:00 winter time: it began in summer time
        assert_eq!(day(1_824_973_200), 1_824_933_600);
        assert!(midnight(util::unix_now()) <= util::unix_now());
    }
    #[test]
    fn tools_are_told_from_programs() {
        assert!(in_path(Path::new(&util::expand(r"%windir%\system32"))) && !in_path(Path::new(r"D:\Projekt")));
    }
    #[test]
    fn units() {
        // (number() reads by the language, which other tests switch: only what both read alike)
        let c = |s: &str| convert(s).map(|c| (c.value.replace(',', "."), c.unit));
        let is = |v: &str, u: &'static str| Some((v.to_string(), u));
        assert_eq!(c("5 km in meilen"), is("3.106856", "mi"));
        assert_eq!((c("12345678 g in kg"), c("99999999 cm in m")), (is("12345.678", "kg"), is("999999.99", "m")));
        assert_eq!((c("20zoll in cm"), c("5 in in cm"), c("5 cm in in")), (is("50.8", "cm"), is("12.7", "cm"), is("1.968504", "in")));
        assert_eq!((c("3 GB in MB"), c("3 tb to bytes")), (is("3072", "MB"), is("3298534883328", "B")));
        assert_eq!((c("100 °F in °C"), c("-40 c in f"), c("0 c -> k")), (is("37.77778", "°C"), is("-40", "°F"), is("273.15", "K")));
        assert_eq!((c("90 km/h in m/s"), c("90 min in h"), c("0 km in m")), (is("25", "m/s"), is("1.5", "h"), is("0", "m")));
        assert_eq!(convert("1 pfund in g").unwrap().value, "500");
        // other kinds, no number, no such unit, colder than possible, and what is only a text
        for s in ["5 km in kg", "km in meilen", "5 km in", "5 km", "5 in", "-300 c in f", "-5 km in m", "urlaub in m", "7 tage in tibet", "log in", "1.2.3.4 km in m", "", " in ", "ß in m", "5 ß in m"] {
            assert_eq!(convert(s), None, "{s}");
        }
    }
}
