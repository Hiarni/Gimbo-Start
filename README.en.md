<div align="center">

<img src="https://cdn.jsdelivr.net/gh/twitter/twemoji@14.0.2/assets/svg/1f1e9-1f1ea.svg" width="18" alt="DE"> <a href="README.md">Deutsch</a> &nbsp;·&nbsp; <img src="https://cdn.jsdelivr.net/gh/twitter/twemoji@14.0.2/assets/svg/1f1ec-1f1e7.svg" width="18" alt="GB"> <b>English</b>

<img src="docs/icon.png" width="112" alt="Gimbo Start">

# Gimbo Start

**Your own Start menu for Windows, with your own symbol on the taskbar.**

Six layouts · your own Start button · fast search · pins and groups · about 2 MB · does not patch Windows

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

## Your own designs, by day and by night

![Settings: three designs of your own, below them the change between day and night](docs/screenshots/en/eigene.png)

- **Keep a look:** store colours, layout, side bar and Start button under a name and put them on again with one click.
- **Pass it on:** every design can be saved as a file and loaded on another PC.
- **Two in turn:** one by day, the other in the evening, by the clock or together with the light and dark mode of Windows.

## Workspace: everything in its place

![Right-click on a group: start workspace, beside it the places for a window](docs/screenshots/en/arbeitsumgebung.png)

If you like, a group starts all its programs together and puts every window where it belongs, on the second screen too.
Move the windows into place once and choose **Keep window places**, or give each program a fixed place by right-click. Whatever is already open is only moved to its place. In the search the name of the group is enough.

## A side bar just the way you like it

![Five side bars: accent, colourful, tinted, tiles and one put together freely with names](docs/screenshots/en/stile.png)

- **Six ready styles** with one click: fine, accent, colourful, tinted, tiles, circles. You set colour, size, spacing and place of the icons yourself, with their names beside them if you like.
- **Every entry by itself:** its own name, colour and shape, plus an icon from the searchable collection, from a picture or from a program.
- **Order by dragging**, in the menu or in the settings. Programs, folders, web sites, places of Windows and lines are added with one click.
- **One for each page:** right-click a tab, and this page gets a side bar of its own. All others keep the common one.

![Designing an entry of the side bar: name, icon from the collection, colour and shape](docs/screenshots/en/sammlung.png)

![The same menu with two pages, each with its own side bar](docs/screenshots/en/seitenleiste.png)

**Normally or as administrator:** For every program in the bar you decide whether it always starts with administrator rights, in the settings or by right-click. Windows asks as usual. Apps that cannot do it start normally.

![Settings: Windows Terminal always starts as administrator from the side bar](docs/screenshots/en/adminstart.png)

## Show only what you need

![The same menu without buttons and search box, with more room between the rows, and as a plain grid](docs/screenshots/en/teile.png)

- **Hide buttons:** “All programs”, power, account, side bar, the plus beside the tabs and the arrow at the end of a row each have a switch. Whatever is missing is still there by right-click.
- **Search box only when typing:** it appears with the first letter.
- **Hide programs:** What is in the way disappears from “All programs” and the search with a right-click and comes back in the settings. If you like, the search still finds it.
- **Delete entries:** Shortcuts that installers leave in the Start menu can be deleted by right-click. Only the shortcut goes to the recycle bin after a question, the program stays. If your recycle bin is switched off, the question says so.
- **Room:** width of the menu and spacing of the rows can be set.

![Settings: bringing hidden programs back, page on opening](docs/screenshots/en/ausgeblendet.png)

![Right-click on a program: delete from the Start menu, with the question beside it](docs/screenshots/en/loeschen.png)

## Search and find

![Open windows, unit conversion and installing in the search](docs/screenshots/en/finden.png)

- **Open windows** are among the results, Enter brings them to the front.
- **Convert units** while typing: `5 km in mi`, `72 f in c`, `5 kw in ps`. Enter copies the result.
- **Install** through winget, if switched on.
- **Order of the results:** you arrange programs, settings, files and web search yourself, and choose the number of programs.

## Shut down later

![Choosing a time in the power menu, the running countdown and the window shortly before](docs/screenshots/en/spaeter.png)

- **In 30 minutes or at 11 pm:** shutting down, restarting, sleep and hibernate can wait. Choose it in the power menu or type it into the search: `shut down in 45`, `hibernate at 11 pm`.
- **Always in view:** the menu shows the time left. There you can put it off or cancel it.
- **No surprise:** a minute before, a small window offers cancel, 30 minutes more and now. If the PC was asleep at the chosen time, nothing is made up for.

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
| **Groups and folders** | With their own names, can be folded up, everything inside started at once if you like, every window in its place |
| **All programs** | From A to Z with their folders; the most used ones first if you like, new ones carry a dot for three days; single ones can be hidden |
| **Right-click** | Run as administrator once or always, show in folder, recent files of the program, properties, delete from the Start menu, uninstall |
| **Search** | Programs, files, Windows settings, control panel and open windows, forgives typos; calculates, converts units and runs commands; file preview beside it if switched on |
| **Search precisely** | `!yt cats` searches YouTube directly, `!` alone shows all shortcuts, add your own in the settings; for files `ext:pdf`, `kind:image`, `size:>10mb`, `modified:week` |
| **Side bar** | Folders, tools, programs and web sites at the edge, designed freely; folders open as a menu if you like; whatever has no room is behind “…” |
| **Appearance** | Light, warm, dark or like Windows, your own colours, frosted glass, clear or solid, background picture, size 80 to 200% |
| **Place** | At the Start button, left, centred or in the middle of the screen, with a gap of your choice; the Start button on all screens if you like |
| **Keys** | Windows key and Ctrl+Esc, both can be switched off; the Windows key opens Gimbo Start over programs with administrator rights too, without Windows’ own Start menu flashing up; shortcuts such as Win+E stay; Alt+1 to Alt+0 in the menu start the first ten pins; your own shortcuts for programs work everywhere |
| **On opening** | Starts with the page chosen last, and with “All programs” if it was open last, if you like |
| **Mouse** | Middle button on the Start button does what you choose; if you like, the wheel there sets the volume and the menu opens just by pointing; the right button shows the quick menu of Windows (Win+X); in full-screen games the menu stays closed if you like |
| **Windows taskbar** | Alignment, search, grouping, seconds in the clock and more in one place |
| **Power** | Shut down, restart, sleep, hibernate, also later; lock, sign out; you choose which of them appear and whether to be asked first |
| **Settings** | With a search box and a preview that shows every change at once |
| **Backup** | Save all settings, with the pictures of designs you loaded, to one file and bring them back; before every reset and restore Gimbo Start keeps the state before |
| **Self-test** | Checks the Windows key, Start button, start with Windows, pins and more, and mends many things with one click |
| **Updates** | Automatic, notify only or off; signed packages only |
| **Hint in the menu** | While a new version is waiting, the menu shows a symbol of its own, and a click on it leads to the update; can be switched off |

<table>
<tr>
<td><img src="docs/screenshots/en/suche.png" alt="Search"></td>
<td><img src="docs/screenshots/en/einstellungen.png" alt="Settings with preview"></td>
</tr>
<tr>
<td><img src="docs/screenshots/en/allgemein.png" alt="Settings: start with Windows, pinning in the Explorer, backup, self-test"></td>
<td><img src="docs/screenshots/en/updates.png" alt="Settings: updates and about"></td>
</tr>
<tr>
<td><img src="docs/screenshots/en/tasten.png" alt="Settings: your own shortcuts"></td>
<td><img src="docs/screenshots/en/leiste.png" alt="Full side bar, the rest behind three dots"></td>
</tr>
<tr>
<td><img src="docs/screenshots/en/symbolleiste.png" alt="Settings: styles of the side bar with preview"></td>
<td><img src="docs/screenshots/en/knoepfe.png" alt="Settings: buttons and parts, each with its own switch"></td>
</tr>
<tr>
<td><img src="docs/screenshots/en/treffer.png" alt="Settings: order and number of search results"></td>
<td><img src="docs/screenshots/en/einaus.png" alt="Settings: mouse wheel, opening by pointing and choices of the power button"></td>
</tr>
</table>

![Hint at a new version in the menu and in the right-click menu](docs/screenshots/en/hinweis.png)

## Self-test

![Result of the self-test: all well except for one pin](docs/screenshots/en/selbsttest.png)

If something does not respond as expected, **General → Self-test** checks the Windows key, Start button, start with Windows, settings, programs and pins in one go. Whatever is wrong is listed with its reason, and often one click mends it.

## What you can rely on

- **Windows is not patched:** Gimbo Start lays its symbol over the Start button and changes neither Explorer nor system files. Quit it and everything is as before.
- **There at once:** Gimbo Start is ready right after you sign in. The list of programs and the icons are already there when you open the menu.
- **Light:** No processor time when idle and usually 10 to 20 MB of its own memory, up to about 45 MB once the menu has been opened. No service, no search index.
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
