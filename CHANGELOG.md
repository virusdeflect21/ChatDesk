# Changelog

## v0.3.4

**Windows x64 only.** Linux, macOS, and the CLI remain available in [v0.3.3](https://github.com/virusdeflect21/ChatDesk/releases/tag/v0.3.3).

- Starting hidden in Sleep mode now leaves the Google Chat webview unloaded until you open the window or use the enabled CLI. Balanced still keeps background notifications running.
- **Sleep now (pause notifications)** in the tray releases the webview immediately without changing the saved memory mode. Reopen ChatDesk to resume notifications.
- Settings adds **Ctrl+S** to apply, **Revert edits** for unsaved changes, a live custom-theme color sample, and clearer memory-mode descriptions.

## v0.3.3

- Right-click in the Google Chat composer to open the system editing menu for Paste, Cut, Copy, and more.
- The red unread badge appears on the tray icon and supported app icons. Opening ChatDesk keeps the badge visible while Google Chat still reports unread messages, even if you missed the notification sound.

## v0.3.2

- ChatDesk checks GitHub Releases on startup and can install the next stable Windows, Linux, or macOS release from Settings. Installation verifies the correct asset and its SHA-256 digest before replacing the app, then restarts it with the existing profile.
- Added `chatdesk-cli update --check` and `chatdesk-cli update` for checking and installing the latest verified CLI package through npm. CLI updates can run while the desktop app is closed.
- Added tests covering update selection, checksum failures, archive extraction, and Windows replacement. Install this version manually once to get future in-app updates.

## v0.3.1

- Added CLI commands for searching and selecting an existing Drive file via Google Chat's native file suggestions, then submitting it with an explicit send command. Review any access prompt in the app.
- Added separate commands to paste a local photo into the Chat composer and submit it once the CLI can verify the preview. Supports PNG, JPEG, GIF and WebP up to 4 MiB.
- Updated the README and the loadable `chatdesk-cli` skill with the attachment workflows. The release includes updated desktop builds and the npm CLI package.

## v0.3.0

### Desktop
- Added a Settings window with Google Chat, ASCII Heaven, Shiny Sunset, and custom JSON themes. Import a file or edit the theme in the app.
- Compact layout can hide Home, discovery, and help entries. Chat links reuse the main window, sign-in popups remain available, and external web links open in the system browser.
- Added an opt-in tray sleep mode on Windows, Linux, and macOS. It releases the webview after 30 seconds and pauses notifications until the next wake. Balanced retains the webview and background notifications.
- Windows now uses WebView2's normal renderer isolation and JavaScript memory limits. Removed repeated forced working-set trims and the hard V8 heap cap. Linux uses the GTK webview container. ChatDesk can open without a system tray, and Reset app data can return from the event loop to restart the app.

### CLI
- Added the separate `chatdesk-cli` npm package. List conversations, open a conversation, read rendered messages, and submit text through the signed-in desktop session, including when it is hidden in the tray. Google Chat API credentials are not required.
- CLI access is off by default. Sending requires the matching open conversation, an empty composer, and explicit confirmation. The CLI reports a submission separately from delivery.
- Added installation, theme authoring, and troubleshooting instructions to the README and agent guidance in `skills.md`.

### Downloads
- Windows x64 executable
- Linux x64 archive
- macOS Apple silicon archive
- `chatdesk-cli-0.3.0.tgz` for npm and npx

## v0.2.3

**New**
- **No more "Home" landing screen.** ChatDesk now skips Google Chat's mostly empty "Головна"/"Home" pane (the one with the search bar your screenshot highlighted) and lands you directly in your conversation list. It works by auto-clicking the "Chats" item once per load while the UI builds; if Google changes the layout, it silently falls back to normal behavior. You can still open Home yourself from the left rail — ChatDesk only skips it on launch.

## v0.2.2

**Fixes**
- **Reset App Data could fail to restart.** The new instance could start before the old one released the single-instance lock, so it would just poke the dying process and exit. The single-instance listener is now stopped and joined before the app respawns.
- **Reset could leave profile files behind.** The WebView2 browser process needs a moment to release the profile after teardown; ChatDesk now waits (up to 5 s) for it to exit before wiping the directory.

**New**
- **Unread counter on the Windows tray icon:** the red badge now shows the actual unread count (1–99) drawn into the icon itself, messenger-style. Tooltip shows the exact number. Linux/macOS keep the plain red-dot badge.

**Quality of life**
- Your **login is remembered across updates and reinstalls**: the session lives in the app's data directory (`%LOCALAPPDATA%\ChatDeskWeb` on Windows), not with the executable. Installing a new ChatDesk build — or putting the exe somewhere else — keeps you signed in.
- Fresh README with banner, per-OS install guides and troubleshooting; new in-repo logo/banner art.

**Behind the scenes**
- Verified there are no leak paths in the shell itself: the event loop holds no per-message allocations, tray/notification state is bounded, and working-set trims run on the whole WebView2 process tree.

## v0.2.1

**New**
- **Linux and macOS builds.** The same app now ships for Windows, Linux (webkit2gtk) and macOS (WKWebView). Autoboot works everywhere: `HKCU\...\Run` key (Windows), `~/.config/autostart` entry (Linux), LaunchAgent (macOS).
- **Links open in your browser on a plain click** — Docs, Drive, Meet, Calendar, anything shared in chat. Previously, google.com-hosted targets were silently swallowed instead of opening.
- **Even less RAM:** V8 heap cap 128→96 MB, disk cache 16→8 MB, media cache 4→2 MB, idle cache trims 20→15 s, hidden trims 30→20 s.
- **Off-screen window guard:** if a monitor was unplugged, the saved window position is ignored instead of restoring off-screen.

## v0.2.0

**New**
- **Start with Windows (autoboot)** switch in the tray menu, plus **Start hidden in tray** — both remembered.
- **Window memory:** size, position and maximized state persist between launches.
- **Zoom** (in/out/reset, persisted), **Back / Forward / Reload / Back to Chat**, **Check for updates**, **Reset app data** — all in the tray menu.
- **~50% lower RAM and CPU than v0.1.0:** intensive wake-up throttling enabled, V8 heap cap 256→128 MB, caches halved, idle trims 45→20 s, hidden trims 60→30 s.

## v0.1.0

- Initial release: ~0.7 MB shell around chat.google.com with tray icon, unread badge, balloon notifications, isolated profile, single-instance lock, deep-sleep mode.
