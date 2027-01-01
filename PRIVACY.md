# TinyToys privacy policy

Publisher: NaTra19
Effective date: 2026-12-31

TinyToys has no account, no ads and no telemetry. The publisher runs no server and receives no data from the app. What TinyToys reads and saves stays on your PC, except for the network requests listed below.

## What TinyToys reads

It reads these on your PC, for the tools you use. All tools are on after installation; you can switch each one off in Settings.

- **Clipboard:** when you copy, paste or compare with a tool. Advanced Copy reads the Windows clipboard history when you open its list. Content that another app marks as private is not previewed or saved by Advanced Copy.
- **Keyboard and mouse:** your shortcuts, and key presses TinyToys sends to the app you paste into. If you let Screen Capture take over the Windows capture keys (TinyToys asks once; you can change it in Settings), it watches the keyboard for Print Screen, Win+Shift+S and Win+Shift+R. Mouse clicks are read while recording, to draw click rings. Typed keys are not recorded or logged.
- **Windows and apps:** window titles, icons, program names and paths, installed apps, window previews and resource use. Quick Access reads the apps pinned in the Windows Start menu to build its first layout.
- **Tab titles (Quick Switch):** to show and switch tabs, Quick Switch reads the titles of tabs in Chrome, Edge, Brave, Firefox and Windows Terminal windows, and on Windows 11 in Notepad and File Explorer, through Windows accessibility (UI Automation). This happens on your PC while the switcher is open. Tab titles are not saved, logged or sent. You can turn this off.
- **Screen:** for screenshots, recordings, text and QR code reading, and the Color Picker.
- **Saved captures:** the Captures window lists the pictures and recordings in your screenshots and recordings folders and shows their thumbnails. Other files there are not shown.
- **Sound:** during an MP4 recording, the sound your PC plays (on by default) and your microphone (off by default). Audio devices are used only while recording. TinyToys does not use the webcam.
- **Processes, network connections and hardware:** for Performance. System info does not read serial numbers, product keys or your Wi-Fi network name. It shows the device name and network addresses but leaves them out of "Copy".

## What TinyToys saves, and for how long

| Data | How long |
| --- | --- |
| Settings, including shortcuts, chosen folders and places, excluded apps | Until you change or delete them |
| Quick Access layout: pinned apps, files and folders (names, app IDs, paths), and backup copies of the layout | Until you delete them |
| Quick Access Recent: app IDs and the time you started them | Until you press Clear or turn Recent off |
| Desk Notes (text files), note positions and recovery copies | Until you delete them; notes in the trash are removed after 30 days by default |
| Color Picker history | Limited to a set number of colors; you can clear it |
| Screenshots and recordings | Saved in Pictures\TinyToys and Videos\TinyToys, or the folders you choose, until you delete them |
| Temporary files: pasted files, dragged pictures, recording work files | Pasted files are removed after 24 hours, at the next start or file paste. Dragged pictures and leftover recording files are cleaned up at a later start |
| Downloaded Vietnamese text reader | Until you remove it in Settings |
| Performance history (off by default): totals for CPU, memory, disk, network and GPU, and the names, CPU and memory use of the busiest processes | 1, 7 (default) or 30 days, at most 100 MB. Old files are removed only while recording or when you open the history |
| Logs: errors, counts and timings, not meant to contain clipboard text, notes or window titles | The last seven daily files |

A screenshot that you copy is an ordinary clipboard item. If Windows clipboard history or clipboard sync is on, Windows may keep or sync it. If you save into a synced folder, your sync service uploads it.

## HTTP Client

| Data | How it is kept |
| --- | --- |
| Collections and their environments | Plain files in the folder you choose (by default "TinyToys HTTP" in Documents) |
| Secret values, sign-in tokens, shared and global environments, cookies, open tabs | Encrypted for your Windows account (Windows Data Protection), until you delete them |
| History (on by default, 500 entries): method, address, status, time and request | Not encrypted. Sign-in fields, common credential headers and common token parameters are hidden. Other text you type into a request, including passwords typed into a body, is saved as typed |
| Response bodies (off by default) | Encrypted, up to 1 MB each |
| Large responses | Temporary files, not encrypted, deleted when the tab or window closes or at the next start |

You can turn history off, clear it, forget saved secrets and remove cookies in the app. In collections, values you do not mark as secret are stored as plain text. Exported files include stored secrets only if you choose to; text typed into a request body is exported as typed.

## What goes over the network

TinyToys uses the network only in these cases:

1. **HTTP Client:** when you send a request or get a token. What you put in the request goes to the server you address, including redirects the app follows. For a token sign-in, TinyToys opens your browser and waits for the answer on your own PC (127.0.0.1).
2. **Vietnamese text recognition:** only if you press Download. TinyToys gets a third-party Tesseract program from nuget.org and language data from github.com, and checks both against fixed hashes. These sites see your IP address. Your pictures are not sent; text is read on your PC.
3. **Other Windows OCR languages:** only if you ask for one. The Microsoft Store version opens Windows Settings. The other versions (installer, portable or built from source) ask first, then let Windows download the language with administrator approval.

Links you open (for example in a note or from a QR code) open in your browser or mail app, which follows its own policy.

## Administrator rights

The Microsoft Store version does not ask for administrator rights. The other versions ask only when you turn on the FPS counter (this adds your account to the Windows group "Performance Log Users") or add a Windows OCR language.

## Sharing

The publisher does not collect, sell or share your data. Data leaves your PC only as described above, or when you copy, export or share it yourself.

## Your choices and deleting data

- Your data is on your PC, and you can open, copy and delete it at any time.
- Switch off a tool, or Recent, history or tab reading, in Settings.
- Uninstalling the Microsoft Store version removes the app's private storage, including settings, notes and history. Copy notes you want to keep first. Screenshots, recordings, HTTP collections, exports and other files in your own folders stay.
- The other versions keep their data, also after uninstalling, in %APPDATA%\TinyToys and %LOCALAPPDATA%\TinyToys. Delete these folders to remove it.

## Changes

Changes to this policy are published on this page with a new effective date.

## Contact

Open an issue at https://github.com/natra19/TinyToys/issues. Issues are public, so do not include private information.
