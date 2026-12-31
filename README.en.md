<div align="center">

<img src="https://cdn.jsdelivr.net/gh/twitter/twemoji@14.0.2/assets/svg/1f1e9-1f1ea.svg" width="18" alt="DE"> <a href="README.md">Deutsch</a> &nbsp;·&nbsp; <img src="https://cdn.jsdelivr.net/gh/twitter/twemoji@14.0.2/assets/svg/1f1ec-1f1e7.svg" width="18" alt="GB"> <b>English</b>

<img src="docs/icon.png" width="112" alt="Gimbo Start">

# Gimbo Start

**Your own Start menu for Windows, with your own symbol on the taskbar.**

Six layouts · your own Start button · fast search · pins and groups · about 1.6 MB · does not patch Windows

![Version](https://img.shields.io/github/v/release/Hiarni/Gimbo-Start?label=Version&color=c8963c)
![Windows](https://img.shields.io/badge/Windows-11-0078d4?logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0naHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmcnIHZpZXdCb3g9JzAgMCAyNCAyNCcgZmlsbD0nd2hpdGUnPjxwYXRoIGQ9J00zIDNoMThhMSAxIDAgMCAxIDEgMXYxMmExIDEgMCAwIDEtMSAxaC03djJoM3YySDd2LTJoM3YtMkgzYTEgMSAwIDAgMS0xLTFWNGExIDEgMCAwIDEgMS0xem0xIDJ2MTBoMTZWNXonLz48L3N2Zz4%3D&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-Direct2D-b7410e?logo=rust&logoColor=white)
![License](https://img.shields.io/badge/License-GPL--3.0-f5a623)

[**Download**](../../releases/latest) · [**All versions**](../../releases) · [**Changelog**](CHANGELOG.en.md)

<sub>Windows 11 (64-bit) · setup or portable EXE · no administrator rights · German and English · light, warm and dark</sub>

</div>

![The menu in the Slim layout](docs/screenshots/en/menue.png)

<table>
<tr>
<td><img src="docs/screenshots/en/spalten.png" alt="Two columns layout"></td>
<td><img src="docs/screenshots/en/raster.png" alt="Grid layout"></td>
</tr>
<tr>
<td><img src="docs/screenshots/en/kacheln.png" alt="List and tiles layout"></td>
<td><img src="docs/screenshots/en/suchleiste.png" alt="Search bar layout"></td>
</tr>
<tr>
<td><img src="docs/screenshots/en/zentrale.png" alt="Hub layout"></td>
<td><img src="docs/screenshots/en/anzeigen.png" alt="Slim with widgets above the programs"></td>
</tr>
</table>

## Quick start

1. Run the **setup** from [Releases](../../releases/latest), or unzip the **portable ZIP** and start `GimboStart.exe`.
2. Press the Windows key or click the new symbol. Shortcuts that were pinned in Windows are already there.
3. Right-click a program to pin, unpin or rename it. **Gimbo Start settings** opens everything else.

> If SmartScreen warns: *More info* → *Run anyway*. Windows' own Start menu stays available with Shift+Windows key.

## Your own symbol on the taskbar

![18 symbols in their three states](docs/screenshots/en/symbole.png)

Every symbol has three states: at rest, mouse over, menu open. The change is animated if Windows allows animations.
Your own pictures work too, as a single picture or with three states on top of each other. Size and colour are up to you.

## More if you like

![Ready designs](docs/screenshots/en/designs.png)

Out of the box the menu is plain. Each addition has its own switch in the settings:

- **Widgets in the menu:** clock, load of CPU, RAM and graphics card, battery, the music now playing with its buttons, drives, calendar, note and countdown.
- **Windows wallpaper** behind the menu, as frosted glass, darkened, in greyscale or tinted. Eleven ready designs with one click, and your previous look can be brought back.
- **Install programs:** if the search finds no program of that name, it asks Windows’ winget. Nothing is installed without your yes.
- **Your own shortcuts:** a program or pin starts from anywhere with, for example, Ctrl+Alt+B.
- **Pages and folders:** spread your pins over tabs, by time of day if you like. Drag one program onto another to make a folder.

![Pages and folders](docs/screenshots/en/seiten.png)

## Search and find

![Open windows, unit conversion and installing in the search](docs/screenshots/en/finden.png)

- **Open windows** are among the results, Enter brings them to the front.
- **Convert units** while typing: `5 km in mi`, `72 f in c`, `5 kw in ps`. Enter copies the result.
- **Install** through winget, if switched on.

## Usable for everyone

![Menu and settings with a contrast theme](docs/screenshots/en/kontrast.png)

- **Screen readers** such as Windows Narrator read and operate the menu, its choices and the settings.
- **Contrast themes** of Windows are taken over with their colours, nothing see-through.
- **By touch:** swiping scrolls, a long press opens the right-click menu.

## Features

| Area | What it does |
|---|---|
| **Layouts** | Slim, two columns, grid, list and tiles, search bar, hub; all share the same pins |
| **Pins** | By right-click or drag, files, folders and web sites too; a custom icon for each pin, a PNG or JPG too; Ctrl+Z takes changes back |
| **In the Explorer** | Right-click → “Pin to Gimbo Start” for programs, files, folders and drives; switch it on in the settings, in Windows 11 it is below “Show more options” |
| **Groups and folders** | With their own names, can be folded up, everything inside started at once if you like |
| **All programs** | From A to Z with their folders; the most used ones first if you like, new ones carry a dot for three days |
| **Right-click** | Run as administrator, show in folder, recent files of the program, properties, uninstall |
| **Search** | Programs, files, Windows settings, control panel and open windows, forgives typos; calculates, converts units and runs commands; file preview beside it if switched on |
| **Search precisely** | `!yt cats` searches YouTube directly, `!` alone shows all shortcuts, add your own in the settings; for files `ext:pdf`, `kind:image`, `size:>10mb`, `modified:week` |
| **Side bar** | Folders, tools and programs at the edge; folders open as a menu if you like; whatever has no room is behind “…” |
| **Appearance** | Light, warm, dark or like Windows, your own colours, frosted glass, clear or solid, background picture, size 80 to 200% |
| **Place** | At the Start button, left, centred or in the middle of the screen, with a gap of your choice; the Start button on all screens if you like |
| **Keys** | Windows key and Ctrl+Esc, both can be switched off; shortcuts such as Win+E stay; Alt+1 to Alt+0 in the menu start the first ten pins; your own shortcuts for programs work everywhere |
| **Mouse** | Middle button on the Start button does what you choose, the right one shows the quick menu of Windows (Win+X); in full-screen games the menu stays closed if you like |
| **Windows taskbar** | Alignment, search, grouping, seconds in the clock and more in one place |
| **Power** | Shut down, restart, sleep, lock, sign out |
| **Settings** | With a search box and a preview that shows every change at once |
| **Backup** | Save all settings to one file and bring them back; before every reset and restore Gimbo Start keeps the state before |
| **Updates** | Automatic, notify only or off; signed packages only |
| **Hint in the menu** | While a new version is waiting, the menu shows a symbol of its own, and a click on it leads to the update; can be switched off |

<table>
<tr>
<td><img src="docs/screenshots/en/suche.png" alt="Search"></td>
<td><img src="docs/screenshots/en/einstellungen.png" alt="Settings with preview"></td>
</tr>
<tr>
<td><img src="docs/screenshots/en/allgemein.png" alt="Settings: start with Windows, pinning in the Explorer, backup"></td>
<td><img src="docs/screenshots/en/updates.png" alt="Settings: updates and about"></td>
</tr>
<tr>
<td><img src="docs/screenshots/en/tasten.png" alt="Settings: your own shortcuts"></td>
<td><img src="docs/screenshots/en/leiste.png" alt="Full side bar, the rest behind three dots"></td>
</tr>
</table>

![Hint at a new version in the menu and in the right-click menu](docs/screenshots/en/hinweis.png)

## What you can rely on

- **Windows is not patched:** Gimbo Start lays its symbol over the Start button and changes neither Explorer nor system files. Quit it and everything is as before.
- **Light:** No processor time when idle and less than 10 MB of its own memory, usually 12 to 45 MB once the menu has been opened. No service, no search index.
- **Recovers by itself:** If Explorer restarts, the symbol comes back. If Gimbo Start crashes, Windows starts it again.
- **Private:** No account, no telemetry. It connects only to GitHub for updates and to the search engine when you choose a web search. If the search for programs to install is switched on, Windows’ winget fetches its list of programs now and then.

## What it cannot do

- **Recolour the taskbar or fill it with pictures:** That would need a patch inside Explorer, which tends to break with Windows updates.
- **Jump lists** of programs are only shown to Windows' own menu.
- **Next to another Start menu program** both compete for the Windows key. Quit one of them.
- **Settings** are stored in `%APPDATA%\GimboStart`. Uninstalling asks whether to keep them.

<p align="center"><img src="docs/banner.png" width="760" alt="Gimbo Start"></p>

## License and legal

- **License:** [GPL-3.0](LICENSE), without warranty: whoever passes on a changed Gimbo Start has to publish the source code under the same licence.
- **Third-party components:** The EXE contains Rust libraries under MIT (see [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)), the setup is built with [Inno Setup](https://jrsoftware.org/isinfo.php).
- **Trademarks:** Microsoft and Windows are trademarks of Microsoft. Gimbo Start is not affiliated with Microsoft.

## Build

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Test
```

Needs Rust (MSVC) and the Visual Studio Build Tools. With Inno Setup 6 it also builds the setup; releases are built by the workflow.

---

<div align="center"><sub>Developed by <a href="https://github.com/Hiarni">Hiarni</a> · <a href="LICENSE">GPL-3.0</a></sub></div>
