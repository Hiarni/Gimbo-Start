<div align="center">

<img src="https://cdn.jsdelivr.net/gh/twitter/twemoji@14.0.2/assets/svg/1f1e9-1f1ea.svg" width="18" alt="DE"> <b>Deutsch</b> &nbsp;·&nbsp; <img src="https://cdn.jsdelivr.net/gh/twitter/twemoji@14.0.2/assets/svg/1f1ec-1f1e7.svg" width="18" alt="GB"> <a href="README.en.md">English</a>

<img src="docs/icon.png" width="112" alt="Gimbo Start">

# Gimbo Start

**Ein eigenes Startmenü für Windows, mit eigenem Symbol auf der Taskleiste.**

Sechs Layouts · eigener Startknopf · schnelle Suche · Anheften und Gruppen · rund 2 MB groß · greift nicht in Windows ein

![Version](https://img.shields.io/github/v/release/Hiarni/Gimbo-Start?label=Version&color=c8963c)
![Windows](https://img.shields.io/badge/Windows-11-0078d4?logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0naHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmcnIHZpZXdCb3g9JzAgMCAyNCAyNCcgZmlsbD0nd2hpdGUnPjxwYXRoIGQ9J00zIDNoMThhMSAxIDAgMCAxIDEgMXYxMmExIDEgMCAwIDEtMSAxaC03djJoM3YySDd2LTJoM3YtMkgzYTEgMSAwIDAgMS0xLTFWNGExIDEgMCAwIDEgMS0xem0xIDJ2MTBoMTZWNXonLz48L3N2Zz4%3D&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-Direct2D-b7410e?logo=rust&logoColor=white)
![Lizenz](https://img.shields.io/badge/Lizenz-GPL--3.0-f5a623)

[**Herunterladen**](../../releases/latest) · [**Alle Versionen**](../../releases) · [**Änderungen**](CHANGELOG.md)

<sub>Windows 11 (64 Bit) · Setup oder portable EXE · keine Administratorrechte · Deutsch und Englisch · hell, warm und dunkel</sub>

</div>

![Das Menü im Layout Schlank](docs/screenshots/de/menue.png)

<table>
<tr>
<td><img src="docs/screenshots/de/spalten.png" alt="Layout Zwei Spalten"></td>
<td><img src="docs/screenshots/de/raster.png" alt="Layout Raster"></td>
</tr>
<tr>
<td><img src="docs/screenshots/de/kacheln.png" alt="Layout Liste und Kacheln"></td>
<td><img src="docs/screenshots/de/suchleiste.png" alt="Layout Suchleiste"></td>
</tr>
<tr>
<td><img src="docs/screenshots/de/zentrale.png" alt="Layout Zentrale"></td>
<td><img src="docs/screenshots/de/anzeigen.png" alt="Schlank mit Anzeigen über den Programmen"></td>
</tr>
</table>

## Schnellstart

1. **Setup** aus [Releases](../../releases/latest) ausführen, oder die **portable ZIP** entpacken und `GimboStart.exe` starten.
2. Windows-Taste drücken oder auf das neue Symbol klicken. Was in Windows als Verknüpfung angeheftet war, ist schon da.
3. Rechtsklick auf ein Programm heftet an, löst oder benennt um. **Gimbo Start einstellen** öffnet alles Weitere.

> Bei einer SmartScreen-Warnung: *Weitere Informationen* → *Trotzdem ausführen*. Das Startmenü von Windows bleibt mit Umschalt+Windows-Taste erreichbar.

## Eigenes Symbol auf der Taskleiste

![18 Symbole in ihren drei Zuständen](docs/screenshots/de/symbole.png)

Jedes Symbol zeigt drei Zustände: Ruhe, Maus darüber, Menü offen. Der Wechsel ist animiert, wenn Windows Animationen erlaubt.
Eigene Bilder gehen auch, als einzelnes Bild oder mit drei Zuständen übereinander. Größe und Farbe sind wählbar.

## Nach Wunsch mehr

![Fertige Designs](docs/screenshots/de/designs.png)

Ab Werk ist das Menü schlicht. Was dazukommt, schaltest du in den Einstellungen einzeln ein:

- **Anzeigen im Menü:** Uhr, Auslastung von CPU, RAM und Grafikkarte, Akku, laufende Musik mit Tasten, Laufwerke, Kalender, Notiz und Countdown.
- **Hintergrundbild von Windows** hinter dem Menü, als Milchglas, abgedunkelt, in Graustufen oder eingefärbt. Elf fertige Designs mit einem Klick, das bisherige Aussehen lässt sich zurückholen.
- **Programme installieren:** Findet die Suche kein Programm mit diesem Namen, fragt sie winget von Windows. Installiert wird erst nach deinem Ja.
- **Eigene Tastenkürzel:** Ein Programm oder eine Anheftung startet überall mit zum Beispiel Strg+Alt+B.
- **Seiten und Ordner:** Anheftungen auf Reiter verteilen, auf Wunsch je nach Tageszeit. Ein Programm auf ein anderes ziehen ergibt einen Ordner.

![Seiten und Ordner](docs/screenshots/de/seiten.png)

## Eigene Designs, am Tag und in der Nacht

![Einstellungen: drei eigene Designs, darunter der Wechsel zwischen Tag und Nacht](docs/screenshots/de/eigene.png)

- **Aussehen merken:** Farben, Aufbau, Symbolleiste und Startknopf unter einem Namen ablegen und mit einem Klick wieder anziehen.
- **Weitergeben:** Jedes Design lässt sich als Datei speichern und auf einem anderen PC laden.
- **Zwei im Wechsel:** Am Tag das eine, abends das andere, nach Uhrzeit oder zusammen mit dem hellen und dunklen Modus von Windows.

## Arbeitsumgebung: alles an seinem Platz

![Rechtsklick auf eine Gruppe: Arbeitsumgebung starten, daneben die Plätze für ein Fenster](docs/screenshots/de/arbeitsumgebung.png)

Eine Gruppe startet auf Wunsch alle ihre Programme zusammen und stellt jedes Fenster dorthin, wo es hingehört, auch auf dem zweiten Bildschirm.
Fenster einmal hinschieben und **Fensterplätze merken** wählen, oder jedem Programm per Rechtsklick einen festen Platz geben. Was schon offen ist, wird nur an seinen Platz gestellt. In der Suche genügt der Name der Gruppe.

## Symbolleiste ganz nach deinem Geschmack

![Fünf Symbolleisten: Akzent, Bunt, Hauch, Kacheln und eine frei zusammengestellte mit Namen](docs/screenshots/de/stile.png)

- **Sechs fertige Stile** mit einem Klick: Fein, Akzent, Bunt, Hauch, Kacheln, Kreise. Farbe, Größe, Abstand und Platz der Symbole stellst du selbst ein, auf Wunsch stehen die Namen daneben.
- **Jeder Eintrag für sich:** eigener Name, eigene Farbe und Form, dazu ein Symbol aus der Sammlung mit Suche, aus einem Bild oder von einem Programm.
- **Reihenfolge durch Ziehen**, im Menü oder in den Einstellungen. Programme, Ordner, Webseiten, Orte von Windows und Trennlinien kommen mit einem Klick dazu.
- **Je Seite eine eigene:** Rechtsklick auf einen Reiter, und diese Seite bekommt ihre eigene Symbolleiste. Alle anderen behalten die gemeinsame.

![Einen Eintrag der Symbolleiste gestalten: Name, Symbol aus der Sammlung, Farbe und Form](docs/screenshots/de/sammlung.png)

![Dasselbe Menü mit zwei Seiten, jede mit ihrer eigenen Symbolleiste](docs/screenshots/de/seitenleiste.png)

**Normal oder als Administrator:** Für jedes Programm in der Leiste legst du fest, ob es immer mit Administratorrechten startet, in den Einstellungen oder per Rechtsklick. Windows fragt dabei wie gewohnt nach. Apps, die das nicht können, starten normal.

![Einstellungen: Windows-Terminal startet aus der Symbolleiste immer als Administrator](docs/screenshots/de/adminstart.png)

## Nur zeigen, was du brauchst

![Dasselbe Menü ohne Knöpfe und Suchfeld, mit mehr Platz zwischen den Zeilen und als schlichtes Raster](docs/screenshots/de/teile.png)

- **Knöpfe ausblenden:** „Alle Programme“, Ein/Aus, Konto, Symbolleiste, das Plus neben den Reitern und der Pfeil am Ende der Zeile haben je einen Schalter. Was fehlt, erreichst du weiter per Rechtsklick.
- **Suchfeld erst beim Tippen:** Es erscheint mit dem ersten Buchstaben.
- **Programme ausblenden:** Was stört, verschwindet per Rechtsklick aus „Alle Programme“ und der Suche und lässt sich in den Einstellungen zurückholen. Auf Wunsch findet die Suche es weiterhin.
- **Einträge löschen:** Verknüpfungen, die Installationen im Startmenü hinterlassen, löschst du per Rechtsklick. Nur die Verknüpfung kommt nach einer Nachfrage in den Papierkorb, das Programm bleibt. Ist der Papierkorb bei dir abgeschaltet, steht das in der Nachfrage.
- **Platz:** Breite des Menüs und Abstand der Zeilen sind einstellbar.

![Einstellungen: ausgeblendete Programme zurückholen, Seite beim Öffnen](docs/screenshots/de/ausgeblendet.png)

![Rechtsklick auf ein Programm: aus dem Startmenü löschen, daneben die Nachfrage](docs/screenshots/de/loeschen.png)

## Suchen und finden

![Offene Fenster, Umrechnen und Installieren in der Suche](docs/screenshots/de/finden.png)

- **Offene Fenster** stehen bei den Treffern, Eingabe holt sie nach vorn.
- **Umrechnen** beim Tippen: `5 km in mi`, `72 f in c`, `5 kw in ps`. Eingabe kopiert das Ergebnis.
- **Installieren** über winget, wenn eingeschaltet.
- **Reihenfolge der Treffer:** Programme, Einstellungen, Dateien und Websuche ordnest du selbst, auch die Zahl der Programme ist wählbar.

## Später herunterfahren

![Zeit wählen im Ein/Aus-Menü, der laufende Countdown und das Fenster kurz vorher](docs/screenshots/de/spaeter.png)

- **In 30 Minuten oder um 23 Uhr:** Herunterfahren, Neustart, Energie sparen und Ruhezustand gehen auch später. Im Ein/Aus-Menü wählen oder in die Suche tippen: `herunterfahren in 45`, `ruhezustand um 23`.
- **Immer zu sehen:** Die Restzeit steht im Menü. Dort lässt es sich verschieben oder abbrechen.
- **Keine Überraschung:** Eine Minute vorher erscheint ein kleines Fenster mit Abbrechen, 30 Minuten mehr und Jetzt. Hat der PC zur gewählten Zeit geschlafen, wird nichts nachgeholt.

## Für alle bedienbar

![Menü und Einstellungen mit einem Kontrastdesign](docs/screenshots/de/kontrast.png)

- **Vorleseprogramme** wie die Sprachausgabe von Windows lesen Menü, Auswahl und Einstellungen vor und bedienen sie.
- **Kontrastdesigns** von Windows übernimmt Gimbo Start mit deren Farben, ohne Durchsicht.
- **Mit dem Finger:** Wischen blättert, langes Drücken öffnet das Rechtsklick-Menü.

## Funktionen

| Bereich | Was es tut |
|---|---|
| **Layouts** | Schlank, Zwei Spalten, Raster, Liste und Kacheln, Suchleiste, Zentrale; alle nutzen dieselben Anheftungen |
| **Anheften** | Per Rechtsklick oder Ziehen, auch Dateien, Ordner und Webseiten; eigenes Symbol je Anheftung, auch aus einem PNG oder JPG; Strg+Z nimmt Änderungen zurück |
| **Im Explorer** | Rechtsklick → „An Gimbo Start anheften“ für Programme, Dateien, Ordner und Laufwerke; in den Einstellungen einzuschalten, in Windows 11 unter „Weitere Optionen anzeigen“ |
| **Gruppen und Ordner** | Mit eigenem Namen, zuklappbar, auf Wunsch alles darin auf einmal starten, jedes Fenster an seinem Platz |
| **Alle Programme** | Von A bis Z mit ihren Ordnern; auf Wunsch die häufig verwendeten zuerst, neue tragen drei Tage lang einen Punkt; einzelne lassen sich ausblenden |
| **Rechtsklick** | Einmal oder immer als Administrator starten, im Ordner zeigen, zuletzt verwendete Dateien des Programms, Eigenschaften, aus dem Startmenü löschen, deinstallieren |
| **Suche** | Programme, Dateien, Windows-Einstellungen, Systemsteuerung und offene Fenster, verzeiht Tippfehler; rechnet, wandelt Einheiten um und startet Befehle; Dateivorschau daneben, wenn eingeschaltet |
| **Gezielt suchen** | `!yt katzen` sucht direkt auf YouTube, `!` allein zeigt alle Kürzel, eigene kommen in den Einstellungen dazu; bei Dateien `ext:pdf`, `art:bild`, `größe:>10mb`, `geändert:woche` |
| **Symbolleiste** | Ordner, Werkzeuge, Programme und Webseiten am Rand, frei gestaltbar; Ordner klappen auf Wunsch als Menü auf; was keinen Platz hat, liegt hinter „…“ |
| **Aussehen** | Hell, Warm, Dunkel oder wie Windows, eigene Farben, Milchglas, durchsichtig oder deckend, Hintergrundbild, Größe 80 bis 200 % |
| **Platz** | Am Startknopf, links, in der Mitte oder in der Bildschirmmitte, mit wählbarem Abstand; auf Wunsch der Startknopf auf allen Bildschirmen |
| **Tasten** | Windows-Taste und Strg+Esc, beide abschaltbar; die Windows-Taste öffnet Gimbo Start auch über Programmen mit Administratorrechten, ohne dass das Startmenü von Windows aufblitzt; Kürzel wie Win+E bleiben; Alt+1 bis Alt+0 starten im Menü die ersten zehn Anheftungen; eigene Kürzel für Programme gelten überall |
| **Beim Öffnen** | Beginnt mit der zuletzt gewählten Seite und auf Wunsch mit „Alle Programme“, wenn es zuletzt offen war |
| **Maus** | Mittlere Taste auf dem Startknopf frei belegbar; auf Wunsch regelt das Mausrad dort die Lautstärke, und das Menü öffnet schon beim Zeigen; rechte Taste zeigt das Schnellmenü von Windows (Win+X); in Vollbildspielen bleibt das Menü auf Wunsch zu |
| **Windows-Taskleiste** | Ausrichtung, Suche, Gruppieren, Sekunden in der Uhr und mehr an einem Ort |
| **Ein/Aus** | Herunterfahren, neu starten, Energie sparen, Ruhezustand, auch erst später; sperren, abmelden; du wählst, was davon erscheint und ob vorher nachgefragt wird |
| **Einstellungen** | Mit Suchfeld und Vorschau, die jede Änderung sofort zeigt |
| **Sicherung** | Alle Einstellungen samt den Bildern geladener Designs in einer Datei sichern und zurückholen; vor jedem Zurücksetzen und Wiederherstellen hebt Gimbo Start den Stand davor auf |
| **Selbsttest** | Prüft Windows-Taste, Startknopf, Start mit Windows, Anheftungen und mehr und behebt vieles mit einem Klick |
| **Updates** | Automatisch, nur Hinweis oder aus; nur signierte Pakete |
| **Hinweis im Menü** | Wartet eine neue Version, erscheint im Menü ein eigenes Symbol, und ein Klick darauf führt zum Update; abschaltbar |

<table>
<tr>
<td><img src="docs/screenshots/de/suche.png" alt="Suche"></td>
<td><img src="docs/screenshots/de/einstellungen.png" alt="Einstellungen mit Vorschau"></td>
</tr>
<tr>
<td><img src="docs/screenshots/de/allgemein.png" alt="Einstellungen: Autostart, Anheften im Explorer, Sicherung, Selbsttest"></td>
<td><img src="docs/screenshots/de/updates.png" alt="Einstellungen: Updates und Info"></td>
</tr>
<tr>
<td><img src="docs/screenshots/de/tasten.png" alt="Einstellungen: eigene Tastenkürzel"></td>
<td><img src="docs/screenshots/de/leiste.png" alt="Volle Symbolleiste, der Rest hinter drei Punkten"></td>
</tr>
<tr>
<td><img src="docs/screenshots/de/symbolleiste.png" alt="Einstellungen: Stile der Symbolleiste mit Vorschau"></td>
<td><img src="docs/screenshots/de/knoepfe.png" alt="Einstellungen: Knöpfe und Teile einzeln ein- und ausschalten"></td>
</tr>
<tr>
<td><img src="docs/screenshots/de/treffer.png" alt="Einstellungen: Reihenfolge und Zahl der Suchtreffer"></td>
<td><img src="docs/screenshots/de/einaus.png" alt="Einstellungen: Mausrad, Öffnen beim Zeigen und Auswahl des Ein/Aus-Knopfs"></td>
</tr>
</table>

![Hinweis auf eine neue Version im Menü und im Rechtsklick-Menü](docs/screenshots/de/hinweis.png)

## Selbsttest

![Ergebnis des Selbsttests: alles in Ordnung bis auf eine Anheftung](docs/screenshots/de/selbsttest.png)

Reagiert etwas nicht wie erwartet, prüft **Allgemein → Selbsttest** in einem Zug Windows-Taste, Startknopf, Autostart, Einstellungen, Programme und Anheftungen. Was nicht stimmt, steht mit Grund da, und oft genügt ein Klick zum Beheben.

## Darauf ist Verlass

- **Kein Eingriff in Windows:** Gimbo Start legt sein Symbol über den Startknopf und verändert weder Explorer noch Systemdateien. Beendest du es, ist sofort alles wie vorher.
- **Sofort da:** Gimbo Start ist gleich nach dem Anmelden bereit. Programmliste und Symbole liegen schon vor, wenn du das Menü öffnest.
- **Sparsam:** Im Leerlauf keine Prozessorzeit und meist 10 bis 20 MB eigener Speicher, nach dem Öffnen des Menüs bis etwa 45 MB. Kein Dienst, kein Suchindex.
- **Fängt sich selbst:** Startet der Explorer neu, kommt das Symbol zurück. Stürzt Gimbo Start ab, startet Windows es neu.
- **Privat:** Kein Konto, keine Telemetrie. Verbindungen gibt es nur zu GitHub für Updates und zur Suchmaschine, wenn du eine Websuche auswählst. Ist die Suche nach Programmen zum Installieren eingeschaltet, lädt winget von Windows dafür ab und zu seine Programmliste.

## Was nicht geht

- **Taskleiste umfärben oder mit Bildern füllen:** Das ginge nur mit einem Eingriff in den Explorer, und der bricht gern nach Windows-Updates.
- **Sprunglisten** von Programmen zeigt Windows nur seinem eigenen Menü.
- **Neben einem anderen Startmenü-Programm** streiten sich beide um die Windows-Taste. Eines davon beenden.
- **Einstellungen** liegen in `%APPDATA%\GimboStart`. Die Deinstallation fragt, ob sie bleiben sollen.

<p align="center"><img src="docs/banner.png" width="760" alt="Gimbo Start"></p>

## Lizenz und Rechtliches

- **Lizenz:** [GPL-3.0](LICENSE), ohne Gewähr: Wer Gimbo Start verändert weitergibt, muss den Quellcode unter derselben Lizenz offenlegen.
- **Fremdkomponenten:** Die EXE enthält Rust-Bibliotheken unter MIT (siehe [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)), das Setup ist mit [Inno Setup](https://jrsoftware.org/isinfo.php) gebaut.
- **Marken:** Microsoft und Windows sind Marken von Microsoft. Gimbo Start steht in keiner Verbindung zu Microsoft.

## Bauen

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Test
```

Benötigt Rust (MSVC) und die Visual Studio Build Tools. Mit Inno Setup 6 entsteht auch das Setup; Releases baut der Workflow.

---

<div align="center"><sub>Entwickelt von <a href="https://github.com/Hiarni">Hiarni</a> · <a href="LICENSE">GPL-3.0</a></sub></div>
