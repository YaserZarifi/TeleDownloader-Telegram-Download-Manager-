<div align="center">

<img src="assets/banner.png" alt="TeleWire, the modern Telegram download manager" width="100%" />

<br />

[![Latest release][release-badge]][latest-release]
[![Downloads][downloads-badge]][releases]
[![Stars][stars-badge]][stargazers]
[![Forks][forks-badge]][forks]
[![Issues][issues-badge]][issues]
[![Last commit][commit-badge]][commits]
[![MIT license][license-badge]](LICENSE)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-informational?style=flat-square)
![Built with](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-orange?style=flat-square)

**Browse any chat's media, pull files over parallel connections, and never lose progress.**

[**⬇️ Download**][latest-release] · [Features](#features) · [How it works](#how-downloading-works) · [Privacy](#privacy) · [FAQ](#faq) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md)

</div>

---

## Why TeleWire

TeleWire signs into your own Telegram account and downloads files straight to your disk. There is no server, no bot and no relay in the middle. The Rust backend is a Telegram client, the same way the official desktop app is, so the only two parties exchanging file bytes are Telegram's data centers and your machine.

It is free, open source and MIT licensed. There is nothing to pay for, ever.

<div align="center">

| 🔒 No middleman | ⚡ Parallel speed | 💾 Crash safe | 🕵️ Zero telemetry |
|:---:|:---:|:---:|:---:|
| Talks to Telegram directly | Several connections per file | Resumes exactly where it stopped | No analytics, no tracking |

</div>

---

## TeleWire in numbers

<div align="center">

| | | | |
|:---:|:---:|:---:|:---:|
| ![Stars][stars-badge] | ![Forks][forks-badge] | ![Watchers][watchers-badge] | ![Open issues][issues-badge] |
| ![Clones][clones-badge] | ![Page views][views-badge] | ![All downloads][downloads-badge] | ![Latest release downloads][latest-downloads-badge] |
| ![Commits per month][activity-badge] | ![Contributors][contributors-badge] | ![Repo size][size-badge] | ![Top language][language-badge] |

<sub>Clones and page views are collected daily by a GitHub Action and count from the day tracking started.</sub>

</div>

---

## Screenshots

<div align="center">

<img width="100%" alt="TeleWire main window" src="https://github.com/user-attachments/assets/cce502c7-e18f-4fbd-989c-09e889b8e928" />

</div>

---

## Features

| | |
|---|---|
| 💬 **Every chat** | Channels, groups, bots, one-to-one chats and Saved Messages, all grouped and searchable |
| 🎞️ **Every file type** | Video, audio, photos and documents (mp4, mkv, pdf, zip and more), classified from MIME type and filename |
| 🖼️ **Media previews** | Photo and video artwork loads on demand in list and grid views. Preview controls open images and Telegram previews before download, and completed images or videos open in an in-app viewer. Missing previews have a clear fallback. |
| 🕹️ **Game library grouping** | Nearby cover art, multipart archives and regional or language variants are grouped in the browser |
| ⚡ **Parallel downloads** | Each file is split into 512 KiB chunks pulled by several connections at once |
| 🧠 **Adaptive speed** | Worker count is tuned from measured throughput instead of a fixed guess |
| 🛟 **Crash-safe resume** | Kill the app mid-transfer and it picks up from exactly where it stopped |
| 🗂️ **Folder choices** | Save files flat, by chat and month, or grouped by file type |
| 🔁 **Queue recovery** | Unfinished jobs return paused after restart; completed history stays available |
| 🎛️ **Queue control** | Pause, resume, cancel and retry, with live per-connection throughput |
| 🔔 **Update notifications** | Checks GitHub for new releases and shows the changelog before you decide whether to open it |

---

## How it compares

| | TeleWire | Official Telegram app | Bot based downloaders | Command line tools |
|---|:---:|:---:|:---:|:---:|
| Files go straight from Telegram to your disk | ✅ | ✅ | ❌ | ✅ |
| Desktop app with a visual interface | ✅ | ✅ | ❌ | ❌ |
| Per-chat media library with sorting | ✅ | 🟡 | ❌ | ❌ |
| Parallel chunked downloads | ✅ | 🟡 | 🟡 | 🟡 |
| Resume after a crash | ✅ | 🟡 | ❌ | 🟡 |
| Queue with priority and retry | ✅ | ❌ | 🟡 | 🟡 |
| Free and open source | ✅ | ✅ | 🟡 | 🟡 |

✅ yes, 🟡 depends on the tool, ❌ no. The last three columns describe categories, so individual tools will differ.

---

## Install

Grab a package from the [latest release][latest-release].

The browser can switch between list and grid views. Library has separate Not downloaded, Queued and Downloaded tabs; the list headers sort by number, name, size, date or status. Queued files follow download priority, and live transfer progress is shown in Transfers. Grid tile shape is configurable in Settings, and the Library ordering can be changed in Settings. Game variants show their region or language and ask you to choose before a single-file download; bulk download skips ambiguous variants and explains how to choose them individually. Multipart archives download all parts together.

| Platform | Package | Get it |
|---|---|---|
| 🪟 Windows x64 | `.exe` setup or `.msi` | [Download][latest-release] |
| 🐧 Debian, Ubuntu and derivatives (x86_64) | `.deb` | [Download][latest-release] |
| 🐧 Other Linux distributions (x86_64) | `.AppImage` | [Download][latest-release] |

Image viewing and video playback use the platform WebView. The Linux AppImage bundles GStreamer media support; video codec availability in other packages depends on the system, so a particular video format may not play on every machine. TeleWire still keeps the downloaded file available in its destination folder.

<details>
<summary><b>Linux install commands</b></summary>

<br />

Debian based systems:

```bash
sudo apt install ./<downloaded-file>.deb
```

AppImage:

```bash
chmod +x ./TeleWire_*.AppImage
./TeleWire_*.AppImage
```

If the AppImage reports a FUSE error, run it with `--appimage-extract-and-run`.

Telegram setup on Linux needs a running Secret Service keyring, such as GNOME Keyring or KWallet with its Secret Service interface enabled.

</details>

<details>
<summary><b>Windows note about WebView2Loader.dll</b></summary>

<br />

If the v1.0 EXE installer leaves TeleWire unable to open with a missing `WebView2Loader.dll` message, uninstall that copy and use the `TeleWire_1.0.0_x64_en-US.msi` asset from the same release. The MSI ships the loader next to `telewire.exe`.

</details>

> [!NOTE]
> Builds are unsigned for now, so Windows SmartScreen and macOS Gatekeeper may warn on first launch.

---

## First run

1. Open TeleWire.
2. Sign in with your phone number and login code, or choose **Sign in with QR code** and scan it in Telegram under **Settings → Devices → Link Desktop Device**.
3. Enter your two-step verification password if Telegram asks for it.

TeleWire uses your account's existing access to chats and files. Nothing more.

---

## How downloading works

```mermaid
flowchart LR
    A[Message media<br/>metadata] --> B[Preallocate<br/>name.part]
    B --> C[Split into<br/>512 KiB chunks]
    C --> D[(Shared chunk<br/>queue)]
    D --> E1[Worker 1]
    D --> E2[Worker 2]
    D --> E3[Worker N]
    E1 --> F[Flush to disk<br/>+ manifest]
    E2 --> F
    E3 --> F
    F --> G{All chunks<br/>done?}
    G -->|yes| H[Verify size,<br/>atomic rename]
    G -->|no| D
```

<details>
<summary><b>The details, step by step</b></summary>

<br />

1. The file size comes from the message's media metadata.
2. The destination is preallocated to full size as `<name>.part`.
3. The file is divided into 512 KiB chunks. This is not arbitrary. Telegram requires the request length to divide 1 MiB, the offset to be a multiple of 4 KiB, and a single request never to cross a 1 MiB boundary.
4. Several workers pull from one shared queue of chunk indices. This is work stealing: a slow connection simply takes fewer chunks instead of holding up a fixed range.
5. Adaptive mode starts with two workers when the file has enough chunks left and the connection limit allows it. It measures what each extra worker adds, removes it if it does not help, and tries again after a cooldown.
6. A sidecar manifest records which chunks are confirmed flushed to disk, so relaunching after a crash resumes precisely instead of restarting or quietly corrupting the file.
7. When the transfer finishes, the byte count is verified and `.part` is atomically renamed. **A file with its real name on disk is always complete.**

Flood waits only slow down the affected worker, for exactly as long as Telegram asks. The rest of the job keeps running.

</details>

---

## Privacy

**Zero telemetry.** The app signs into a real Telegram account, so this is a concrete claim and one you can check in the source.

- No analytics or crash reporting. When online, update checks request only public release metadata from GitHub. They send no Telegram account, file or usage data.
- Telegram traffic happens in Rust. You choose whether to open a release page, and TeleWire never downloads or installs updates on its own.
- The only network services involved are Telegram and GitHub's public release API and releases page. Fonts are bundled into the app.
- An API hash saved by an older TeleWire build lives in your operating system's keychain (Windows Credential Manager, macOS Keychain or Linux Secret Service), not in a config file.
- The MTProto session lives in a SQLite file in your per-user app data directory, locked down to owner-only permissions. The session key is never logged and never reaches the frontend.

If crash or usage reporting is ever added, it will be explicit opt-in.

> [!WARNING]
> **Security caveat, stated plainly.** TeleWire uses [`grammers`](https://codeberg.org/Lonami/grammers) for MTProto. Its maintainer states that the crypto and authentication code has not been formally audited. He uses it himself and trusts it, but recommends that anyone deploying it somewhere security-critical review `grammers-crypto` and the auth portion of `grammers-mtproto` personally. Since this app handles a real account login, it is worth knowing before you use it.

---

## FAQ

<details>
<summary><b>Is it safe to sign in with my account?</b></summary>

<br />

Your session stays on your machine and nothing goes through a server of ours. Still, read the security caveat in the Privacy section about the `grammers` crypto code before you decide.

</details>

<details>
<summary><b>Can Telegram limit or ban my account for using it?</b></summary>

<br />

TeleWire uses Telegram's normal client API and waits out every flood wait for as long as Telegram asks. Telegram sets the rules though, so there is no guarantee. Avoid running huge bulk downloads around the clock.

</details>

<details>
<summary><b>Why is a download slower than I expected?</b></summary>

<br />

Speed depends on Telegram's data center, your connection and any flood waits on your account. Adaptive mode adds workers only when they actually raise throughput, so it may settle on fewer connections than you would guess.

</details>

<details>
<summary><b>Where do my files go?</b></summary>

<br />

To the folder you pick in Settings. You can save them flat, by chat and month, or grouped by file type. Files still downloading end in `.part`, and a file with its real name is always complete.

</details>

<details>
<summary><b>A video will not play inside the app</b></summary>

<br />

Playback uses your system WebView, so some codecs may be missing on your machine. The downloaded file is still in your destination folder and opens fine in any normal player.

</details>

<details>
<summary><b>Windows says WebView2Loader.dll is missing, or SmartScreen warns me</b></summary>

<br />

For the missing DLL, use the `.msi` from the same release. The SmartScreen warning appears because builds are unsigned for now.

</details>

<details>
<summary><b>Sign in fails on Linux</b></summary>

<br />

Make sure a Secret Service keyring such as GNOME Keyring or KWallet is running. For an AppImage FUSE error, start it with `--appimage-extract-and-run`.

</details>

---

## Responsible use

TeleWire is a general-purpose download tool, and what you point it at is your call. You are responsible for having the right to download and use whatever you access with your account, the same expectation that applies to Telegram's official client.

---

## Build from source

<details>
<summary><b>Prerequisites</b></summary>

<br />

- **Rust 1.85 or newer** (the `grammers` 0.10 crates use Rust edition 2024)
- **Node.js 18+**
- A platform webview: **WebView2** on Windows (preinstalled on Windows 11), **WebKitGTK** on Linux, **WKWebView** on macOS

For Linux builds, install the [Tauri Linux prerequisites][tauri-prerequisites] and the D-Bus development headers (`libdbus-1-dev` on Ubuntu and Debian).

For Windows x64 installers, install Visual Studio Build Tools with the **Desktop development with C++** workload and run `rustup target add x86_64-pc-windows-msvc`. The MSVC build links the WebView2 loader into `telewire.exe`, and the installers still set up the WebView2 Runtime when Windows needs it. MinGW-w64 works for local development.

</details>

```bash
git clone https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-.git
cd TeleDownloader-Telegram-Download-Manager-
npm install
npm run app              # run it
npm run bundle:windows   # build the Windows x64 NSIS and MSI installers
```

Windows installers are written to `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/`. On Linux, run `npm run bundle -- --bundles deb,appimage` and find the packages under `src-tauri/target/release/bundle/`.

Other scripts:

```bash
npm run dev     # frontend only, in a browser, against fixture data
npm run build   # type-check and bundle the frontend
```

<details>
<summary><b>Telegram credentials for builders</b></summary>

<br />

Register the app once at <https://my.telegram.org/apps>. For a local build, copy the example file and fill in the API ID and hash before packaging:

```bash
cp src-tauri/telewire.credentials.example src-tauri/telewire.credentials
# fill in the two values, then
npm run bundle:windows
```

The file is gitignored. You can also pass `TELEWIRE_API_ID` and `TELEWIRE_API_HASH` as build environment variables. The GitHub release workflow reads both from repository Actions secrets, so people using those releases can go straight to phone or QR sign-in.

</details>

<details>
<summary><b>How releases are built</b></summary>

<br />

Every push to `master`, including merged pull requests, builds Windows and Linux x64 packages in parallel on GitHub Actions. The workflow checks that TeleWire opens from the Windows EXE, the Linux `.deb` and the AppImage before publishing all four packages together. Linux packages are built and checked on Ubuntu 22.04, so compatibility can vary across distributions.

Release builds add the workflow run number to the patch version in `src-tauri/tauri.conf.json`, so successive installers have distinct versions.

</details>

---

## Project status

| Milestone | Status |
|---|---|
| **M1** Phone, code and 2FA login, session persists across restarts | ✅ Done, verified against a live account |
| **M2** Paginated media browsing for real chats | ✅ Done |
| **M3** Single-file download with progress | ✅ Done |
| **M4** Parallel chunked downloads | ✅ Done |
| **M5** Queue with pause, resume, cancel and retry | ✅ Done |
| **M6** Crash resume, adaptive concurrency, auto-organised folders | 🟡 Implemented. Resume-after-kill has not yet been tested across a full matrix of file sizes |
| **M7** Installers for Windows, macOS and Linux | 🟡 Windows x64 and Linux x86_64 are built by GitHub Actions. The macOS target is configured and waiting for build and runtime testing |

**On the roadmap:** cross-channel search, duplicate detection by file hash, a per-connection throughput graph, and CI-built signed installers.

---

## Activity

<div align="center">
<img src="https://repobeats.axiom.co/api/embed/REPOBEATS_ID.svg" alt="TeleWire repository activity" width="100%" />
</div>

---

## Contributors

<div align="center">
<a href="https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=YaserZarifi/TeleDownloader-Telegram-Download-Manager-" alt="TeleWire contributors" />
</a>
</div>

---

## Star history

<div align="center">
<a href="https://star-history.com/#YaserZarifi/TeleDownloader-Telegram-Download-Manager-&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=YaserZarifi/TeleDownloader-Telegram-Download-Manager-&type=Date&theme=dark" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=YaserZarifi/TeleDownloader-Telegram-Download-Manager-&type=Date" />
    <img alt="TeleWire star history chart" src="https://api.star-history.com/svg?repos=YaserZarifi/TeleDownloader-Telegram-Download-Manager-&type=Date" width="70%" />
  </picture>
</a>
</div>

## Support the project

If TeleWire saves you time, a ⭐ on the repo helps more people find it. Bug reports and pull requests are welcome, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Credits

<img src="assets/logo.png" alt="TeleWire logo" width="72" align="right" />

Developed by **Yaser Zarifi**.

[![GitHub](https://img.shields.io/badge/GitHub-YaserZarifi-181717?style=flat-square&logo=github)](https://github.com/YaserZarifi)
[![LinkedIn](https://img.shields.io/badge/LinkedIn-Yaser%20Zarifi-0A66C2?style=flat-square&logo=linkedin)](https://www.linkedin.com/in/mohammad-yaser-zarifi/)

## License

MIT, see [LICENSE](LICENSE). Compatible with the MIT/Apache-2.0 dual license of `grammers`.

[release-badge]: https://img.shields.io/github/v/release/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square&label=release
[downloads-badge]: https://img.shields.io/github/downloads/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/total?style=flat-square&label=downloads
[latest-downloads-badge]: https://img.shields.io/github/downloads/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/latest/total?style=flat-square&label=latest%20release
[stars-badge]: https://img.shields.io/github/stars/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square&logo=github&label=stars
[forks-badge]: https://img.shields.io/github/forks/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square&logo=github&label=forks
[watchers-badge]: https://img.shields.io/github/watchers/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square&logo=github&label=watchers
[issues-badge]: https://img.shields.io/github/issues/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square&label=issues
[commit-badge]: https://img.shields.io/github/last-commit/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square&label=last%20commit
[activity-badge]: https://img.shields.io/github/commit-activity/m/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square
[contributors-badge]: https://img.shields.io/github/contributors/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square
[size-badge]: https://img.shields.io/github/repo-size/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square
[language-badge]: https://img.shields.io/github/languages/top/YaserZarifi/TeleDownloader-Telegram-Download-Manager-?style=flat-square
[clones-badge]: https://img.shields.io/endpoint?style=flat-square&url=https%3A%2F%2Fraw.githubusercontent.com%2FYaserZarifi%2FTeleDownloader-Telegram-Download-Manager-%2Ftraffic-stats%2Fclones.json
[views-badge]: https://img.shields.io/endpoint?style=flat-square&url=https%3A%2F%2Fraw.githubusercontent.com%2FYaserZarifi%2FTeleDownloader-Telegram-Download-Manager-%2Ftraffic-stats%2Fviews.json
[license-badge]: https://img.shields.io/badge/license-MIT-blue?style=flat-square
[latest-release]: https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/releases/latest
[releases]: https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/releases
[stargazers]: https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/stargazers
[forks]: https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/network/members
[issues]: https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/issues
[commits]: https://github.com/YaserZarifi/TeleDownloader-Telegram-Download-Manager-/commits/master
[tauri-prerequisites]: https://v2.tauri.app/start/prerequisites/#linux
