# <img src="packaging/assets/Square44x44Logo.targetsize-96_altform-unplated.png" width="36" alt=""> TinyToys

TinyToys brings 12 tools to the Windows system tray. Choose the ones you use and set your own keyboard shortcuts. No account required.

- **Quick Access** opens with `Alt+Space`. Search for an app or launch a pinned file.
- **Screen Capture** reads text from screenshots locally and records MP4 or GIF clips.
- **Advanced Copy** collects text from several selections so you can paste it all at once.
- **Performance** can log CPU and memory use so you can investigate a slowdown later.
- **HTTP Client** breaks down request times by stage, including each redirect.

[Install](#install) · [Build from source](#build-from-source) · [Default shortcuts](#default-shortcuts)

<img src="assets/readme/overview.png" width="800" alt="Overview with switches and keyboard shortcuts for individual tools">

## Install

Download from the [latest release](https://github.com/natra19/TinyToys/releases/latest), for 64-bit Windows 10 or 11:

- **Installer** (`..._x64_setup.exe`): installs for your Windows account, without administrator rights. Run a newer one to update.
- **Portable** (`..._x64_portable.zip`): unpack it and start `tinytoys.exe`.

The files are not signed, so Windows may show "Windows protected your PC". Compare the download with `SHA256SUMS.txt`, then choose **More info** > **Run anyway**.

Uninstalling keeps your settings and notes in `%APPDATA%\TinyToys` and `%LOCALAPPDATA%\TinyToys`. Delete these folders to remove them.

## Launch apps and switch windows

Group pins into folders in **Quick Access**. Type to find an installed app or pick a tool from the side rail. **Quick Switch** groups open windows by app and shows a live preview of the selected window.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/access-dark.png">
  <img src="assets/readme/access-light.png" width="600" alt="Quick Access with pinned apps and two folders, Adobe and Everyday">
</picture>

## Capture and reuse text

- **Screen Capture** can blur part of a screenshot, pin it on screen or read a QR code. You can also trim MP4 recordings.
- **Advanced Copy** appends each selection with `Alt+Shift+C`. Press `Ctrl+V` to paste the collected text.
- **Desk Notes** turns clipboard text into a sticky note and saves notes and checklists as Markdown files.

## Investigate a slowdown

Watch CPU use per core in **Performance** or match network connections to processes. Turn on **Record history** to look back at a spike and see which processes used the most CPU or memory. History stays on your PC.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/cores-dark.png">
  <img src="assets/readme/cores-light.png" width="800" alt="Performance showing 60 seconds of CPU activity across 12 logical processors">
</picture>

## Inspect an HTTP request

Import requests from Postman or Bruno into **HTTP Client**. Open **Timeline** after sending a request to see how much time went into the connection, the wait for a response and the download.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/timeline-dark.png">
  <img src="assets/readme/timeline-light.png" width="800" alt="HTTP Client timeline with the name lookup, connect, TLS, sending, waiting and download times of a redirected request">
</picture>

## Other tools

- **Color Picker** copies a color from the screen. **Always On Top** pins a window above others.
- **Awake** keeps your PC awake during a long task without changing your power plan.
- **Compare & Format** compares snippets and formats JSON, XML, YAML, TOML and SQL.
- **Converter** works offline with units, timestamps and time zones.

## Build from source

On 64-bit Windows 10 or 11, install [Rust](https://rustup.rs/) 1.95 or later with the MSVC toolchain and Visual Studio Build Tools with the C++ workload and a Windows SDK.

```powershell
git clone https://github.com/natra19/TinyToys.git
cd TinyToys
cargo run --release -p tinytoys
```

TinyToys starts in the system tray. Click its icon to open settings.

Screen recording requires Windows 10 version 2004 or later. On Windows N editions, install the Media Feature Pack for MP4.

## Default shortcuts

Screen Capture can also handle `Print Screen`, `Alt+Print Screen`, `Win+Shift+S` and `Win+Shift+R` instead of Snipping Tool. TinyToys asks once when you open it, and you can change this anytime in Screen Capture settings.

<details>
<summary>Show keyboard shortcuts by tool</summary>

| Tool | Action | Shortcut |
| --- | --- | --- |
| Quick Access | Open launcher | `Alt+Space` |
| Quick Switch | Preview and switch windows | `` Alt+` `` |
| Screen Capture | Take a screenshot | `Win+Shift+Z` |
| | Record or stop | `Win+Shift+E` |
| Color Picker | Pick a color | `Win+Shift+X` |
| Advanced Copy | Open paste menu | `Alt+Shift+V` |
| | Paste plain text | `Alt+Shift+P` |
| | Append a selection | `Alt+Shift+C` |
| | Copy without line breaks | `Alt+Shift+X` |
| Desk Notes | Create a note | `Alt+Shift+N` |
| | Create a note from the clipboard | `Alt+Shift+B` |
| | Hide or show notes | `Alt+Shift+H` |
| Always On Top | Keep a window on top | `Alt+Shift+T` |
| Performance | Open the full window | `Alt+Shift+M` |
| | Toggle the corner overlay | `Alt+Shift+O` |
</details>

## License

TinyToys is licensed under [GPL-3.0-only](LICENSE) with an additional attribution term in [NOTICE](NOTICE). If you distribute TinyToys or a work based on it, follow the GPL and keep the attribution described in the notice.

- The Rust app uses [Slint](https://slint.dev/) under GPL-3.0 for its interface.
- Intel's [PresentMon](third_party/presentmon/README.md) is bundled under the MIT license.
- City data comes from [GeoNames](https://www.geonames.org/) under CC BY 4.0.

Product names and logos in the screenshots belong to their respective owners.
