# PresentMon (bundled)

The official console program, unmodified. `fps_capture` in `tt-win` starts it to read frame times.

| | |
|---|---|
| Version | 2.6.1 (commit `95d0312ab564d89f4b98278a3501ba347259f6cb`) |
| Source | https://github.com/GameTechDev/PresentMon/releases/download/v2.6.1/PresentMon-2.6.1-x64.exe |
| Size | 980320 bytes |
| SHA-256 | `809c339627136cb618b1c702a330045614d90bed42a9a4c74f0d817d8142845a` |
| Signature | Authenticode, `CN=Intel Corporation`, thumbprint `BF07AF4995EFFDB3CAA3466D6AB616136A1762CC`, timestamped |
| Licence | MIT: [LICENSE.txt](LICENSE.txt), third-party notices in [THIRD_PARTY.txt](THIRD_PARTY.txt) and [CEREAL.txt](CEREAL.txt) |

`apps/tinytoys/build.rs` checks the SHA-256 and copies the program and the three notice files next to
`tinytoys.exe`. A release package ships all four. It is never downloaded at run time.

`CEREAL.txt` is ours, not upstream's: the executable contains cereal (BSD-3-Clause), which
`THIRD_PARTY.txt` leaves out. The version is the one of the vcpkg baseline PresentMon pins
(cereal 1.3.2); check it again on an update.

To update: replace the files, check the signature, then change the version and hash here, in
`build.rs` and in `crates/tt-win/src/fps_capture.rs`, and check the flags and CSV columns
against the new version.
