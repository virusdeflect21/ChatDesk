<div align="center">
<img src="media/banner.png" alt="ChatDesk" width="720">

# ChatDesk

Google Chat for **Linux, Windows, and macOS**, with a tray icon, custom themes, and a local terminal companion.

[Downloads](https://github.com/virusdeflect21/ChatDesk/releases) · [Changelog](CHANGELOG.md) · [Agent skill](.agents/skills/chatdesk-cli/SKILL.md)
</div>

ChatDesk is an unofficial Rust desktop client that wraps the ordinary Google Chat website in the system webview. Sign in with any personal or Workspace account that can use Google Chat in the webview. Your organization may restrict sign-in. The desktop app and the CLI both use the signed-in web session.

## Install the desktop app

**v0.3.4 is a Windows-only release.** Linux, macOS, and the CLI remain on [v0.3.3](https://github.com/virusdeflect21/ChatDesk/releases/tag/v0.3.3).

| Platform | Download | Requirements |
|---|---|---|
| Windows 10/11, x64 | [ChatDesk v0.3.4 EXE](https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.4/ChatDesk-v0.3.4-windows-x64.exe) | [Microsoft Edge WebView2 Evergreen Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) |
| Linux, x64 | [ChatDesk v0.3.3 archive](https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.3/ChatDesk-v0.3.3-linux-x64.tar.gz) | GTK 3, WebKitGTK 4.1, and Ayatana AppIndicator. The release builds on Ubuntu 24.04. |
| macOS, Apple silicon | [ChatDesk v0.3.3 archive](https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.3/ChatDesk-v0.3.3-macos-arm64.tar.gz) | macOS with system WebKit |

Run the Windows executable directly. On Linux or macOS, extract the archive with `tar -xzf <downloaded-file>` and run `./chatdesk-web`. These binaries are unsigned. Verify the download came from the project's release page if your OS shows a trust prompt. Sign in inside ChatDesk. Replace the old executable when upgrading to keep your existing session and settings.

## Update ChatDesk and the CLI

On Windows, use **Updates** in **Settings** (v0.3.2 and later) or download the new executable above. The built-in updater verifies the download, replaces the executable, and restarts with your existing profile. Keep the app in a folder you can write to.

There are no Linux, macOS, or CLI updates in v0.3.4. Those update checkers may report a missing build because they check the latest release. To install on those platforms or reinstall the CLI, use the [v0.3.3 downloads](https://github.com/virusdeflect21/ChatDesk/releases/tag/v0.3.3).

## Using ChatDesk

- Open **Settings** from the tray menu or press **Ctrl+,** on Windows/Linux or **⌘+,** on macOS while the Chat page has focus.
- In v0.3.4 Settings, press **Ctrl+S** to apply changes or select **Revert edits** to discard unsaved changes.
- **Compact Chat layout** hides recognized Home, discovery, and help shortcuts in the Google Chat sidebar. Turn it off to restore the default navigation. Google sign-in popups remain available. Chat popups stay in the current window, and external web links open in your browser.
- **Balanced** keeps Chat running in the tray for notifications. On Windows it asks WebView2 to reduce memory use when hidden or unfocused. Linux and macOS leave cache management to their system webviews.
- **Sleep after 30 seconds in tray** releases the Chat webview on all three platforms. Reopening or running a CLI command wakes it. Background notifications pause during sleep, so choose Balanced if you need them.
- On Windows, pair **Sleep after 30 seconds in tray** with **Start hidden in tray** to start without loading Google Chat. Close Settings, then use **Sleep now (pause notifications)** in the tray menu to release the webview immediately without changing your saved memory mode.
- Close the window to keep ChatDesk in the tray. Use **Quit ChatDesk** to exit. If no tray is available, closing the window exits. **Start at login** and **Start hidden in tray** are available from the tray menu.

For Windows rendering problems, you can launch with `CHATDESK_WEB_SOFTWARE_RENDERING=1`. Existing `CHATDESK_WEB_DEEP_SLEEP` and `CHATDESK_WEB_TEARDOWN_SECS` environment overrides still work.

## Create or import a theme

Choose **Google Chat**, **ASCII Heaven** for a terminal palette and mountain art, or **Shiny Sunset** for a warm gradient. To make your own, choose **Custom** and edit the theme JSON in Settings. You can also paste or import a UTF-8 JSON file with any extension, such as `midnight.chatdesk-theme`:

```json
{
  "background": "#151C39",
  "surface": "#202749",
  "text": "#F3F5FF",
  "accent": "#A8BBFF",
  "art": "    *     .\n   /\\   *\n__/  \\____"
}
```

| Key | Effect |
|---|---|
| `background` | Conversation background |
| `surface` | Sidebar and secondary panel background |
| `text` | Conversation text |
| `accent` | Links and artwork |
| `art` | Optional background artwork, up to 480 printable ASCII characters including line breaks |

Use six-digit hex colors and a file smaller than 8 KiB. In v0.3.4, Settings previews valid custom colors as you edit and flags invalid values before saving. Click **Apply settings** to use the theme in Chat. Keep a copy of the theme file to share or reimport later. Styling applies to supported Google Chat elements.

## Install and use chatdesk-cli

The CLI needs Node.js 20+, the desktop app running on the same computer, and **Allow the ChatDesk CLI to access my signed-in session** switched on in Settings. It works with the app hidden in the tray. It uses the regular web interface, without Google Chat API setup, OAuth app registration, or a separate browser login.

Run directly with **npx**:

```sh
npx --package=https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.3/chatdesk-cli-0.3.3.tgz chatdesk-cli --help
```

Or install globally with **npm**:

```sh
npm install -g https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.3/chatdesk-cli-0.3.3.tgz
```

Then use the CLI:

```sh
chatdesk-cli status
chatdesk-cli list
chatdesk-cli open CONVERSATION_ID
chatdesk-cli status
chatdesk-cli read
chatdesk-cli send CONVERSATION_ID --message "Hello from ChatDesk" --yes
```

Use the ID from `list` and verify it in `status` after opening. `read` returns up to 30 messages rendered in the active conversation. Scroll in ChatDesk to load older messages. Sending requires a single line of text, an empty composer, and `--yes`. A `submitted` response records a Send click. Verify delivery in ChatDesk before retrying an uncertain send.

Commands return JSON and failures return a nonzero exit code. The bridge listens on the computer's loopback interface and authenticates with a per-launch token in your ChatDesk data directory. Disable CLI access in Settings to stop accepting commands. Keep the token private and enable the feature only for local agents you trust with your chats.

If `status` reports that Chat is loading, wait a few seconds and retry. If `list` is empty or a command reports an unsupported layout, open ChatDesk and check that you are signed in and the Chats sidebar is expanded. If Google changes its page structure, a selector may need updating. See the [ChatDesk CLI skill](.agents/skills/chatdesk-cli/SKILL.md) for agent usage and send confirmation.

### Attach a Drive file or paste a photo

Open the intended conversation first and verify its ID with `status`. Use the exact Drive filename. The search uses Google Chat's native `@filename` suggestions under **Files**.

```sh
chatdesk-cli drive-search CONVERSATION_ID --name "Project plan.pdf" --yes
chatdesk-cli drive-pick CONVERSATION_ID --name "Project plan.pdf" --yes
chatdesk-cli drive-send CONVERSATION_ID --name "Project plan.pdf" --yes
```

Wait for the picker before selecting. If Chat prompts about the recipient's Drive access after Send, review the choice in ChatDesk. The CLI does not change Drive permissions.

For a local photo, use PNG, JPEG, GIF or WebP up to 4 MiB:

```sh
chatdesk-cli photo-paste CONVERSATION_ID --file ./photo.png --yes
chatdesk-cli photo-send CONVERSATION_ID --name "photo.png" --yes
```

Allow time for the preview to appear. If Chat rejects the paste event or the preview cannot be identified, use **Upload file** in ChatDesk. Both workflows require a clean composer when starting and verify the draft before clicking Send. Check actual delivery in Chat.

## Build and test

Install stable Rust. Windows builds use the MSVC toolchain. On Linux, install `pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev`.

```sh
cargo build --release --locked
npm test
npm pack
```

The desktop executable is under `target/release`. From a local checkout, try `node cli/chatdesk-cli.mjs --help` or run `npm install -g .` to install the CLI.

ChatDesk stores profile and settings under `%LOCALAPPDATA%\ChatDeskWeb` on Windows, `${XDG_CONFIG_HOME:-~/.config}/ChatDeskWeb` on Linux, and `~/Library/Application Support/ChatDeskWeb` on macOS. **Reset app data** in the tray menu removes the locally saved session and settings. To uninstall, disable **Start at login**, quit the app, and remove the executable. Use `npm uninstall -g chatdesk-cli` to remove the CLI.

## Measure Windows tray memory

Quit ChatDesk and disable **Start at login** before testing. From this checkout, run the same command for each executable, changing only its path:

```powershell
.\scripts\measure-windows-memory.ps1 -Exe 'C:\path\to\ChatDesk.exe' -Memory Sleep -Hidden
```

Compare `PrivateMiB`, the sum of private bytes for ChatDesk and its WebView2 processes. Summed working set can count shared pages more than once. The script uses a temporary profile and a blank test page, so this measures hidden startup and tray sleep, not RAM use in signed-in Google Chat.

[MIT License](LICENSE)
