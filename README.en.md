<p align="center">
  <img src="crates/winwebdav-app/resources/winwebdav.png" width="128" height="128" alt="WinWebDAV project icon">
</p>

<p align="center">
  <strong>English</strong> · <a href="README.md">简体中文</a>
</p>

<h1 align="center">WinWebDAV</h1>

<p align="center"><strong>Turn WebDAV into drive letters in Windows Explorer.</strong><br>
Native Win32 desktop app · Written in Rust · In-app WinFsp 2.2 virtual disk by default</p>

> **Current version: 0.2.0 (source).** This document describes the current source tree, including the four-page native interface, Simplified Chinese / English switching, and the new tray interaction. See [Release status and verification scope](#release-status-and-verification-scope) for what is and is not covered by release artifacts.

## Why WinWebDAV

| What you need | How WinWebDAV delivers it |
| --- | --- |
| Use WebDAV like a local disk | Mounts it as a drive letter through the official **WinFsp 2.2** runtime inside the app process, so Explorer can read and write directly. |
| Compatibility with older environments | You can explicitly select **WebClient compatibility mode** in Settings. The app never switches modes silently and reports failures honestly. |
| Native, lightweight, predictable | A pure Win32 four-page UI: Home, Mount, Settings, and About. No embedded browser engine and no unrelated background services. |
| Stay in control of your data | Runs as a standard user, protects saved passwords with current-user DPAPI, sends no telemetry, and keeps configuration and credential boundaries clear. |
| Work in Chinese or English | Switch the interface, tray menu, status messages, and confirmation buttons instantly. Translation resources are extensible, and contributions for other languages are welcome. |

## Highlights

- **Four native pages**: connect to WebDAV from Home; inspect drive letters, ownership, and real capacity on Mount and open a drive in Explorer; manage preferences in Settings; read licenses and third-party notices offline on About.
- **Two explicit mount modes**: the in-app WinFsp virtual disk (default) or WebClient compatibility mode.
- **Explorer delete behavior**: choosing “Move to Recycle Bin” from the context menu (or pressing Delete) on the WinFsp drive permanently deletes the file or folder from the WebDAV server via DELETE. It is not kept in the Windows local Recycle Bin and cannot be restored from it; whether the server keeps its own copy depends on the service.
- **Honest capacity reporting and upload compatibility**: when the server returns a valid quota, WinWebDAV shows total / used / free. When it cannot be determined, the app says “Capacity unknown” and never substitutes local disk capacity. So that Windows Explorer can copy and upload normally, the volume reports a fixed compatibility allowance to the OS; it is only a client-side gate, not the real cloud quota.
- **Large-file uploads**: small files up to 1 MiB keep the in-memory mirror. Larger files get a per-handle private staging file in the system temporary directory; when writing completes (or on the final chunk when Explorer has fixed the length), the content is streamed to the server in a single PUT, with Cleanup as the fallback commit and the staging data kept for retry on failure. The server no longer receives the whole file again for every chunk. The staging limit is 1 TiB per file and also depends on free space on the local temporary drive, the network, and the WebDAV service; closing the handle deletes the staging file.
- **Tray resident**: left-click opens the main window; right-click opens a context menu for startup, display language, and close behavior.
- **Silent startup (on by default)**: launch at Windows sign-in and manual launches both go straight to the system tray without opening or activating the main window. The Settings → Preferences checkbox “Silent startup (run in the tray without opening the window on sign-in or manual launch)” controls manual launches: clear it and save, and the next manual launch shows the main window, while launch at sign-in (<code>--minimized-to-tray</code>) always stays silent. Older <code>ui.json</code> files without <code>silent_start</code> are treated as enabled. If the tray icon cannot be created, the app falls back to showing the main window with a notice. A manual relaunch while the app is already running still reveals the existing main window through the single-instance behavior.
- **Single-instance reuse**: each Windows logon session keeps one GUI main instance. Double-clicking the shortcut while the app is already running only shows, restores, and foregrounds the existing process's main window instead of creating a second resident process. A repeated <code>--minimized-to-tray</code> launch exits silently without revealing a window hidden in the tray.
- **Close policy**: ask every time, minimize to tray, or close directly. Direct close and tray Exit safely unmount drives owned by this instance first.
- **Launch at sign-in**: only an explicit user action writes the current-user <code>HKCU\...\Run</code> value. No service or machine-wide setting is installed.
- **Auto-remount**: applies only to eligible saved profiles (for example, a password saved with DPAPI and an HTTPS URL), is off by default, and never falls back to another mode on failure.
- **Secure defaults**: HTTPS validates certificates and host names; plain HTTP requires explicit confirmation and shows a warning; external mappings and local volumes are read-only in the app.
- **CLI companion**: <code>winwebdav-cli</code> supports scriptable <code>status</code>, <code>list</code>, <code>mount</code>, and <code>unmount</code>.

## System requirements

| Item | Requirement |
| --- | --- |
| Operating system | Designed for Windows 10/11 x64. The measured environment is Windows 11 x64 in a non-administrator session; other versions and architectures are unverified. |
| Default runtime | The official **WinFsp 2.2.x** must be installed. The official installer ships with the distribution and needs administrator/UAC approval during installation; the app itself never elevates at runtime. |
| WebClient compatibility mode | The Windows WebClient (WebDAV redirector) must be usable and is subject to Windows authentication and policy settings. |
| WebDAV server | Any reachable http/https WebDAV service. HTTPS is recommended. |
| Drive letter | At least one free letter from D: to Z:. A:, B:, C:, and occupied letters are never used. |
| Runtime privileges | A standard user account with read/write access to <code>%APPDATA%\WinWebDAV</code>. |
| Building from source | Rust <code>1.101.0-x86_64-pc-windows-msvc</code>; building the installer also requires Inno Setup 7. |

## Installation

The official installer is produced by [scripts/build-installer.ps1](scripts/build-installer.ps1). It installs to <code>%ProgramFiles%\WinWebDAV</code> by default and requires normal UAC confirmation.

~~~powershell
# Interactive installation
.\dist\WinWebDAV-Setup.exe

# Silent installation (administrator PowerShell)
Start-Process -FilePath .\dist\WinWebDAV-Setup.exe `
  -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/LOG="C:\Temp\ww-inno-install.log"' `
  -Verb RunAs -Wait
~~~

- The app and installer are currently **not Authenticode-signed**, so UAC may show “Unknown publisher”. The official WinFsp MSI keeps its original signature. Obtain binaries from a trusted source and verify hashes; do not bypass security prompts.
- The interactive installer's “Select Additional Tasks” page asks whether to create a desktop shortcut; it is **unchecked by default**. When selected, the shortcut starts the normal main window with no arguments; when left unchecked, no shortcut is created. Silent installs also skip it by default; pass <code>/TASKS="desktopicon"</code> or <code>/MERGETASKS="desktopicon"</code> explicitly to create it.
- Uninstall through Settings → Apps → WinWebDAV, or run <code>unins000.exe</code> from the installation directory. By default, uninstalling **keeps** <code>%APPDATA%\WinWebDAV</code> and never uninstalls shared WinFsp. Only an explicit <code>/CLEANUSERDATA=1</code> removes the allow-listed current-user data.
- See the [installation guide](installer/assets/INSTALL.md) and [installer definition](installer/WinWebDAV.iss) for silent options, upgrades, uninstall details, and rollback.

## Quick start

1. Start **WinWebDAV**. It starts silently by default: no main window opens; click the tray icon to open the app on **Home · Connect to WebDAV**.
2. Enter a **profile name** (optional), the **WebDAV URL**, **username**, and **password**; or choose an existing entry from **Saved profile**.
3. Pick a drive letter (automatic selection by default) and a mount mode (in-app WinFsp by default). Select “Remember password” if you want DPAPI-protected storage.
4. Click **Connect**. On success, open **Mount** to see the drive, mode, owner, and real capacity, and use “Switch to this drive (Explorer)” if needed.
5. Use **Save profile** to keep the configuration. A newly typed password is saved only after a successful mount.
6. Use the **Mount** page to review connected drives, disconnect mounts managed by this app, or double-click / press Enter to open the selected drive.

> **Plain HTTP:** Connecting to an <code>http://</code> URL shows a risk confirmation first. Choosing “No” changes no mappings. Prefer HTTPS whenever it is available.

### Tray, closing, and startup

| Action | Result |
| --- | --- |
| **Left-click the tray icon** | Shows and brings the main window to the foreground without opening a menu. Double-click also opens it. |
| **Double-click the shortcut while the app is already running** | Creates no second resident instance: it only shows, restores, and foregrounds the existing process's main window (including one hidden in the tray or minimized to the taskbar). |
| **Right-click the tray icon** | Opens the native context menu: Show main window, read-only drive status, Start with Windows, Language submenu, Ask every time when closing, and Exit. |
| Context menu → **Start with Windows** | Checking writes the current-user Run value (starting with <code>--minimized-to-tray</code>); clicking the checked item again removes it. It is equivalent to the Settings checkbox. |
| Context menu → **Language** | Hovering opens a submenu listing every available language with the current one checked. Choosing a language switches the UI immediately. |
| Context menu → **Ask every time when closing** | Restores the close preference to asking every time and attempts to save it; any previously remembered close behavior is replaced. |
| Context menu → **Exit** | Safely unmounts virtual disks/mappings owned by this instance first, then removes the tray icon and exits. |
| Click the main window's Close button | Follows **Settings → Preferences**: ask every time (default), minimize to tray, or safely unmount and close directly. |

- If the existing <code>WinWebDAV</code> startup value points to another path or arguments, the app only reports it and shows the option unchecked; it **never overwrites it automatically**. Check the item manually if you want to replace it.
- If any mount cannot be unmounted during exit, the window, tray icon, mounts, and auto-remount records are kept and each failure is listed for retry.

### Display language and translations

Choose **Settings → Preferences → Language** and select “简体中文” or “English”. The UI switches immediately, including tray tooltips and subsequent status messages; existing mounts are not touched.

- The preference is stored in <code>%APPDATA%\WinWebDAV\ui.json</code> as <code>language</code>, a BCP 47 tag such as <code>zh-CN</code> or <code>en-US</code>. Older files without the field keep Simplified Chinese.
- If the settings file cannot be written, the new language still applies for the current session and the status area reports the save failure; the previous language may return at the next launch.
- This release covers the native GUI: window title, all four pages, About/licenses, confirmation buttons, tray menus, and status messages. The standalone CLI, installer, and the original <code>THIRD-PARTY-NOTICES.txt</code> text do not change with the in-app language setting.

**Contributing a new language**

Translations are data-driven; no UI code changes are required.

1. Copy [en-US.json](crates/winwebdav-app/resources/locales/en-US.json) to <code>crates/winwebdav-app/resources/locales/&lt;BCP 47 tag&gt;.json</code>, for example <code>ja-JP.json</code>.
2. Update the top-level <code>locale</code> (it must match the file name), <code>native_name</code> (shown in menus), optional <code>direction</code> (currently <code>ltr</code> only), and the <code>messages</code> map.
3. Keep every <code>{name}</code> placeholder intact and translate only the surrounding text. Do not rename keys.
4. Run <code>cargo test -p winwebdav-app</code>. Tests validate key coverage, placeholder consistency, and the completeness of bundled translations.

The [build script](crates/winwebdav-app/build.rs) automatically discovers and embeds new JSON files. After rebuilding, the language appears in both the Settings language drop-down and the tray right-click submenu. Missing keys fall back to Simplified Chinese at runtime, but a contributed language should pass all integrity tests.

## CLI cheat sheet

~~~text
winwebdav-cli --help | -h
winwebdav-cli --version | -V
winwebdav-cli status
winwebdav-cli list
winwebdav-cli mount <URL> --username <NAME> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli mount --profile <PROFILE_ID> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli unmount <DRIVE>
~~~

~~~powershell
# Read-only: WinFsp availability and drives visible to this process
.\dist\winwebdav-cli.exe status

# Default WinFsp mode stays in the foreground; supply the password via an environment variable
.\dist\winwebdav-cli.exe mount https://dav.example.com/dav --username alice --drive W: --password-env WEBDAV_PASSWORD

# Explicit WebClient compatibility mode: one-shot mount, then exit
.\dist\winwebdav-cli.exe mount --profile p_0123456789abcdef --mode webclient

# List WNet network drives; unmount a mapping managed by this app
.\dist\winwebdav-cli.exe list
.\dist\winwebdav-cli.exe unmount W:
~~~

| Topic | Details |
| --- | --- |
| Default mode | <code>mount</code> defaults to <code>--mode winfsp</code> and **stays in the foreground**. Press Ctrl+C to unmount safely and print <code>UNMOUNTED</code>; it is not a one-shot command. |
| WebClient mode | <code>--mode webclient</code> keeps the v1 one-shot behavior; the mapping persists in the Windows session until unmounted, signed out, or restarted. |
| Password source | Only <code>--password-stdin</code>, <code>--password-env &lt;VAR&gt;</code>, or a saved DPAPI credential. Plaintext <code>--password</code> arguments are not accepted. |
| Plain HTTP | Only <code>http://</code> needs <code>--allow-http</code>, and prints a warning once. |
| Cross-process boundary | A WinFsp virtual disk belongs to the process hosting it; <code>list</code>/<code>unmount</code> in another CLI process cannot see or stop it. |
| Output | UTF-8 + LF; results go to stdout and warnings/errors to stderr. See the documentation for error codes and exact fields. |

> The CLI shares the core configuration and security rules with the GUI but does not read the <code>ui.json</code> display language. Its terminal diagnostics remain in Chinese for now; the language setting applies to the graphical app. See [ADR-0003](docs/adr-0003-winfsp-v2.md) and the [verification document](docs/verification-v2.md) for full command semantics, exit codes, and output fields.

## Build and test from source

~~~powershell
# Run from the repository root. If cargo is not on PATH, add %USERPROFILE%\.cargo\bin to the session first.
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo build --workspace --release --locked --offline
~~~

- [scripts/build.ps1](scripts/build.ps1) builds release GUI/CLI binaries and copies them to <code>dist\</code>. [scripts/build-installer.ps1](scripts/build-installer.ps1) validates the payload lock and invokes Inno Setup 7's <code>ISCC.exe</code>. These scripts overwrite their outputs; do not replace frozen release artifacts you need to keep.
- Pushing to <code>main</code> runs the Auto Release workflow: it tests the workspace, builds the GUI/CLI, temporarily installs the official x64 Inno Setup pinned to <code>7.2.0-preview-1</code> with SHA-256 verification, and packages the executables from that commit as an unsigned <code>WinWebDAV-Setup.exe</code> via <code>-PrereleaseSnapshot</code>. Releases use incrementing <code>v&lt;version&gt;-beta&lt;N&gt;</code> tags (for example <code>v0.2.0-beta1</code>, <code>v0.2.0-beta2</code>); before publishing the new prerelease, the workflow deletes every existing GitHub Release in the repository (Git tags are kept so release notes can still be generated), leaving only the latest build on the Releases page. The installer is uploaded together with the portable bundle to that prerelease and Actions artifact; it does not write back to the frozen local <code>dist/</code>. The formal local installer is still built with the flow above.
- To run only the app unit tests, use <code>cargo test -p winwebdav-app</code>. They cover translation key/placeholder integrity, <code>ui.json</code> language validation, Chinese and English status/capacity text, native tray menu structure, and language check marks.
- Local GUI probes live in [tests/e2e](tests/e2e/README.md); requirements, contracts, and ADRs are under [docs](docs/requirements-v2.md).

## Data, security, and uninstall

| Location | Contents and boundaries |
| --- | --- |
| <code>%APPDATA%\WinWebDAV\config.json</code> | Saved profiles: name, normalized URL, drive preference, username. No password or mount mode. |
| <code>%APPDATA%\WinWebDAV\secrets\&lt;profile_id&gt;.dpapi</code> | Current-user DPAPI ciphertext saved only when “Remember password” is selected; cleared when remembering is turned off, identity no longer matches, or the profile is deleted. |
| <code>%APPDATA%\WinWebDAV\mounts.json</code> | WebClient-managed mapping records only; WinFsp mode does not write it. |
| <code>%APPDATA%\WinWebDAV\ui.json</code> | GUI preferences: close behavior, default mount mode, <code>language</code>, <code>auto_connect</code>, <code>silent_start</code>, and auto-remount markers. No password, ciphertext, token, username, or URL. |
| <code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WinWebDAV</code> | Exists only after explicit opt-in and points to the current exe with <code>--minimized-to-tray</code>. |
| <code>%APPDATA%\Microsoft\Windows\Network Shortcuts\</code> | “Network location” shortcuts created only in WebClient mode; no credentials. |

- **Least privilege**: the running app does not write HKLM, install services or drivers, or elevate itself. Current-user settings are written only when you explicitly act or the installer runs.
- **Credentials**: passwords come only from masked input, CLI stdin/environment, or DPAPI-protected saved secrets. They are never written to ordinary configuration, <code>ui.json</code>, Run values, logs, or error text.
- **Transport**: HTTPS validates certificates and host names by default; plain HTTP requires explicit confirmation; authentication headers are stripped on cross-host redirects.
- **Read-only protection**: local volumes and external network mappings are display-only; the app unmounts only mounts it owns and that match its records.
- **<code>ui.json</code> tolerance**: if any recognized field has an invalid type or value, the whole file falls back to defaults with a notice and is not overwritten automatically. A new valid file is written atomically only after you explicitly change a setting.

## Auto-remount and troubleshooting

**Auto-connect** is controlled by the “Auto-connect previously successful profiles on startup (including manual launches)” switch on the Settings page and is off by default. When enabled, both autostart (<code>--minimized-to-tray</code>) and normal launches reconnect the last successfully mounted profiles that still have a saved password in the background, using each record’s actual mode; a failure never falls back to another mode and does not block other drives. A record is kept only after a successful mount with a confirmed saved password. Profiles without a saved password, deleted profiles, plain HTTP URLs, and non-HTTPS URLs are not reconnected automatically. Stale records are cleaned up with a clear notice. If cleanup cannot be persisted, the status area and tray balloon say so explicitly. While the switch is enabled, a clean explicit exit (direct close or tray exit) keeps these successful records so the next autostart or manual launch can reconnect them; explicitly disconnecting one drive, cancelling password saving, or deleting a profile still removes its record. With the switch off, a clean explicit exit clears the records as before. Enabling the switch also records any currently mounted profiles that have saved passwords, using their actual mode.

| Symptom | What to try |
| --- | --- |
| WinFsp is unavailable | Install official WinFsp 2.2, or explicitly choose WebClient compatibility mode under Settings → Default mount mode. There is no silent fallback. |
| Drive in use / no free letter | Choose another letter from D: to Z: on Home, or release the occupied letter. |
| Mount succeeds but capacity is unknown | The server did not return a complete, valid quota; the app status, tray, and CLI still report “Capacity unknown”. To let Explorer copy and upload normally, Windows volume information reports a fixed compatibility allowance (1 PiB total/free). Explorer's capacity bar or numbers therefore do not represent the real cloud quota; actual available space depends on the server. |
| Pasting a large file fails or appears stuck | Files over 1 MiB are first written to a private per-handle staging file in the system temporary directory (usually <code>%TEMP%</code>) and then streamed once with PUT. Make sure the local temporary drive has enough free space, the network is stable, and the WebDAV service accepts a PUT of that size. Server errors are returned by writes or an explicit Flush; failures during Cleanup are only recorded for diagnostics. Staging files are named <code>winwebdav-upload-*.part</code> and are deleted on normal handle close/unmount; a forced process termination may leave one behind, which can be removed manually after confirming the app has exited. The 1 TiB cap is only this app's safety limit and does not mean the cloud service accepts files that large. |
| Unmount or safe exit fails | Close files or programs using the drive and retry. The app keeps the window, tray icon, and records instead of pretending to succeed. |
| Tray icon is missing | Check whether Windows hides or disables it in the notification area. The app re-adds it automatically after Explorer restarts. |
| <code>ui.json</code> is reported invalid | Defaults apply for this session. Choose a preference again in Settings or use “Ask every time when closing” in the tray menu to atomically save a valid file. |

## Licenses and acknowledgements

- **WinWebDAV's own source code** is MIT-licensed; see [LICENSE](LICENSE). Distributed binaries are not MIT-only.
- Distributed binaries statically link LGPL-3.0-only **winfsp / winfsp-sys** components; <code>winfsp-sys</code> is the locally modified copy in this repository. Corresponding license texts, notices, and source-availability information ship with distributions.
- **WinFsp** (Windows File System Proxy, Copyright (C) Bill Zissimopoulos) is an independent third-party component released under GPLv3 with a FLOSS exception; its official repository is <a href="https://github.com/winfsp/winfsp">github.com/winfsp/winfsp</a>. The app does not bundle its DLL and only delayed-loads the officially installed WinFsp 2.2.
- The installer is built with Inno Setup 7, with thanks. For complete third-party licenses and notices, see [THIRD-PARTY-NOTICES.txt](installer/assets/THIRD-PARTY-NOTICES.txt) and the installation directory.

## Release status and verification scope

- The workspace version is **0.2.0**. The multilingual support, tray changes, and README refresh are source changes; the selected new app icon was then applied and the GUI, CLI, and installer under <code>dist/</code> were rebuilt, with sizes and hashes updated in <code>installer/payload-lock.json</code>, the ISS definition, and the build scripts. See the [App icon notes](docs/icon.md). <code>release/WinWebDAV-v0.2.0/</code> is a historical frozen snapshot and was not modified.
- Single-instance reuse is a later source change (<code>crates/winwebdav-app/src/single_instance.rs</code>); the GUI and installer currently under <code>dist/</code> are still builds of the previous commit and do not include it yet. Rebuild and install them for the behavior to take effect.
- The local <code>dist/WinWebDAV-Setup.exe</code> has been rebuilt with the optional desktop shortcut; its size and SHA-256 are recorded in the [App icon notes](docs/icon.md). A sandbox variant verified that silent installs do not create the shortcut by default, an explicit <code>/TASKS=desktopicon</code> creates a shortcut targeting <code>WinWebDAV.exe</code> with no arguments, and uninstall removes it automatically. Real administrator interactive selection and the desktop appearance remain unverified.
- Evidence for these changes consists of unit/structural regression tests, local rebuilds, and resource checks: during the icon rebuild, 106 app tests and 24 CLI tests passed, and the icon resources embedded in the GUI, CLI, and installer were verified. That build used Inno Setup 7.2.0 preview and is unsigned; the formal installer was not actually installed on this system, and the release GUI was not visually inspected on a live desktop, so real UAC and installed-appearance checks remain unverified. Earlier v2 acceptance results do **not** automatically apply to these changes; live WebDAV service integration and the remaining release-process checks are still outstanding.
- Single-instance verification: <code>cargo test -p winwebdav-app --locked</code> passed all 125 tests (including named-mutex ownership, activation message delivery, and timeout-wait regressions). The isolated GUI probe <code>crates/winwebdav-app/tools/gui_single_instance_probe.py</code> passed against the updated debug build: after a normal relaunch, the hidden resident primary kept its original PID and window, which became visible and foregrounded; a relaunch while minimized restored the original window; and a duplicate <code>--minimized-to-tray</code> launch left the hidden window hidden while the launcher exited with code 0. Tests used an isolated temporary data directory and did not touch the older installed version on the system.
- Designed for Windows 10/11 x64; measured on Windows 11 x64. Windows 10, ARM64, x86, and other Windows 11 builds are unverified.
- Known boundaries: the CLI and installer keep their existing Chinese text and do not follow the GUI language setting; original third-party notices are preserved verbatim; only <code>zh-CN</code> and <code>en-US</code> are bundled. Contributions for other languages are welcome and should include a visual check of the translated UI.

## Further reading

- [Requirements (v2)](docs/requirements-v2.md) · [ADR-0003](docs/adr-0003-winfsp-v2.md) · [Verification](docs/verification-v2.md) · [Test plan](docs/test-plan.md)
- [Installation and manual acceptance](installer/assets/INSTALL.md) · [App icon notes](docs/icon.md) · [Third-party notices](installer/assets/THIRD-PARTY-NOTICES.txt)
- [Project repository](https://github.com/qfmc7040/Win-webdav) · [Author on GitHub](https://github.com/qfmc7040)
