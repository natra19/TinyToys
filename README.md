<p align="center">
  <img src="assets/readme/logo.png" width="112" alt="TinyToys logo">
</p>

<h1 align="center">TinyToys</h1>

<p align="center">
  <strong>Small Windows tools in one tray app.</strong><br>
  <sub>Use the ones you want and set your own shortcuts. No account, no ads, no telemetry.</sub>
</p>

<p align="center">
  <a href="https://github.com/natra19/TinyToys/releases/latest"><img src="https://img.shields.io/github/v/release/natra19/TinyToys?sort=semver&color=347ff2" alt="Latest release"></a>
  <a href="#install"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4" alt="Windows 10 and 11"></a>
  <a href="#build-from-source"><img src="https://img.shields.io/badge/Rust-Slint-B7410E?logo=rust&logoColor=white" alt="Built with Rust and Slint"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-64748b" alt="License: GPL-3.0"></a>
</p>

<p align="center">
  <a href="https://github.com/natra19/TinyToys/releases/latest"><b>Download</b></a> &nbsp;·&nbsp;
  <a href="#tools">Tools</a> &nbsp;·&nbsp;
  <a href="#default-shortcuts">Shortcuts</a> &nbsp;·&nbsp;
  <a href="#build-from-source">Build from source</a> &nbsp;·&nbsp;
  <a href="PRIVACY.md">Privacy</a>
</p>

<p align="center">
  <img src="assets/readme/cover.png" width="100%" alt="TinyToys windows: the overview of all tools, processor graphs and the Quick Access launcher">
</p>

## Install

Download from the [latest release](https://github.com/natra19/TinyToys/releases/latest), for 64-bit Windows 10 or 11:

- **Installer** (`..._x64_setup.exe`): installs for your Windows account, without administrator rights. Run a newer one to update.
- **Portable** (`..._x64_portable.zip`): unpack it and start `tinytoys.exe`.

The files are not signed, so Windows may show "Windows protected your PC". Compare the download with `SHA256SUMS.txt`, then choose **More info** > **Run anyway**.

Uninstalling keeps your settings and notes in `%APPDATA%\TinyToys` and `%LOCALAPPDATA%\TinyToys`. Delete these folders to remove them.

## Tools

### Launch and capture

<table>
  <tr><th align="left">Tool</th><th align="left">What it does</th><th align="left">Shortcut</th></tr>
  <tr><td nowrap><img src="assets/readme/tools/quick-access.svg" width="24" height="24" align="top" alt=""> <b>Quick Access</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Open pinned apps, files and folders, or type to find an installed app</td><td nowrap><code>Alt+Space</code></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/quick-switch.svg" width="24" height="24" align="top" alt=""> <b>Quick Switch</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>See open windows grouped by app with a live preview, and the tabs of common browsers</td><td nowrap><code>Alt+`</code></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/screen-capture.svg" width="24" height="24" align="top" alt=""> <b>Screen Capture</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Draw on screenshots, blur parts, read text and QR codes, record MP4 or GIF</td><td nowrap><code>Win+Shift+Z</code></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/color-picker.svg" width="24" height="24" align="top" alt=""> <b>Color Picker</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Copy a color from anywhere on screen</td><td nowrap><code>Win+Shift+X</code></td></tr>
</table>

### Text and notes

<table>
  <tr><th align="left">Tool</th><th align="left">What it does</th><th align="left">Shortcut</th></tr>
  <tr><td nowrap><img src="assets/readme/tools/advanced-copy.svg" width="24" height="24" align="top" alt=""> <b>Advanced Copy</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Paste as plain text, Markdown, JSON or a file, and collect several selections</td><td nowrap><code>Alt+Shift+V</code></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/desk-notes.svg" width="24" height="24" align="top" alt=""> <b>Desk Notes</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Keep sticky notes and checklists, saved as Markdown files</td><td nowrap><code>Alt+Shift+N</code></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/compare-format.svg" width="24" height="24" align="top" alt=""> <b>Compare &amp; Format</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Compare two texts and format JSON, XML, YAML, TOML and SQL</td><td nowrap></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/converter.svg" width="24" height="24" align="top" alt=""> <b>Converter</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Convert units, timestamps and time zones offline</td><td nowrap></td></tr>
</table>

### Windows and network

<table>
  <tr><th align="left">Tool</th><th align="left">What it does</th><th align="left">Shortcut</th></tr>
  <tr><td nowrap><img src="assets/readme/tools/always-on-top.svg" width="24" height="24" align="top" alt=""> <b>Always On Top</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Keep a window above the others</td><td nowrap><code>Alt+Shift+T</code></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/awake.svg" width="24" height="24" align="top" alt=""> <b>Awake</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Keep the PC awake during a long task</td><td nowrap></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/performance.svg" width="24" height="24" align="top" alt=""> <b>Performance</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Watch processes, graphs and connections, with an overlay and optional history</td><td nowrap><code>Alt+Shift+M</code></td></tr>
  <tr><td nowrap><img src="assets/readme/tools/http-client.svg" width="24" height="24" align="top" alt=""> <b>HTTP Client</b>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;</td><td>Send requests, import from Postman or Bruno, and see where the time went</td><td nowrap></td></tr>
</table>

## A closer look

### Investigate a slowdown

Watch each processor core in **Performance** or match network connections to processes. Turn on **Record history** to look back at a spike and see which processes used the most CPU or memory. History stays on your PC.

<p align="center">
  <img src="assets/readme/cores-dark.png" width="800" alt="Performance showing 60 seconds of CPU activity across 12 logical processors">
</p>

### See where a request spends its time

Open **Timeline** in **HTTP Client** after sending a request. It splits the time into connection, wait and download, for each redirect.

<p align="center">
  <img src="assets/readme/timeline-light.png" width="800" alt="HTTP Client timeline with the name lookup, connect, TLS, sending, waiting and download times of a redirected request">
</p>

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
