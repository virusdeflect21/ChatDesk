<div align="center">
<img src="media/banner.png" alt="ChatDesk" width="720">

# ChatDesk

Google Chat for **Linux, Windows, and macOS**, with a tray icon, custom themes, and a local terminal companion.

[Downloads](https://github.com/virusdeflect21/ChatDesk/releases/latest) · [Changelog](CHANGELOG.md) · [Agent skill](.agents/skills/chatdesk-cli/SKILL.md)
</div>

ChatDesk is an unofficial Rust desktop client that wraps the ordinary Google Chat website in the system webview. Sign in with any personal or Workspace account that can use Google Chat in the webview. Your organization may restrict sign-in. The desktop app and the CLI both use the signed-in web session.

## Install the desktop app

ChatDesk is available for **Linux (x64), Windows (x64), and macOS (Apple silicon)**. Download your platform's build from [GitHub Releases](https://github.com/virusdeflect21/ChatDesk/releases/latest).

| Platform | Download | Requirements |
|---|---|---|
| Windows 10/11, x64 | `ChatDesk-vX.Y.Z-windows-x64.exe` | [Microsoft Edge WebView2 Evergreen Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) |
| Linux, x64 | `ChatDesk-vX.Y.Z-linux-x64.tar.gz` | GTK 3, WebKitGTK 4.1, and Ayatana AppIndicator. The release builds on Ubuntu 24.04. |
| macOS, Apple silicon | `ChatDesk-vX.Y.Z-macos-arm64.tar.gz` | macOS with system WebKit |

Run the Windows executable directly. On Linux or macOS, extract the archive with `tar -xzf <downloaded-file>` and run `./chatdesk-web`. These binaries are unsigned. Verify the download came from the project's release page if your OS shows a trust prompt. Sign in inside ChatDesk. Replace the old executable when upgrading to keep your existing session and settings.

## Update ChatDesk and the CLI

Install **v0.3.2** manually once to get the built-in updater. Starting with that version, ChatDesk checks for stable GitHub releases on startup. Open **Settings → Updates** and click **Install update** when a new version is available. The app verifies the download, replaces its executable in place, and restarts. Your profile and settings stay in the same data directory. Keep the app in a folder you can write to.

```sh
chatdesk-cli update --check
chatdesk-cli update
```

The first command reports the available release. The second verifies the package and installs it globally through npm. Run the globally installed `chatdesk-cli` on subsequent invocations. If you use a pinned version via npx, change the URL to the new release to run it through npx. Desktop and CLI updates are independent.

## Using ChatDesk

- Open **Settings** from the tray menu or press **Ctrl+,** on Windows/Linux or **⌘+,** on macOS while the Chat page has focus.
- **Compact Chat layout** hides recognized Home, discovery, and help shortcuts in the Google Chat sidebar. Turn it off to restore the default navigation. Google sign-in popups remain available. Chat popups stay in the current window, and external web links open in your browser.
- **Balanced** keeps Chat running in the tray for notifications. On Windows it asks WebView2 to reduce memory use when hidden or unfocused. Linux and macOS leave cache management to their system webviews.
- **Sleep after 30 seconds in tray** releases the Chat webview on all three platforms. Reopening or running a CLI command wakes it. Background notifications pause during sleep, so choose Balanced if you need them.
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

Use six-digit hex colors and a file smaller than 8 KiB. Click **Apply settings** to preview and save. Keep a copy of the theme file to share or reimport later. Styling applies to supported Google Chat elements.

## Install and use chatdesk-cli

The CLI needs Node.js 20+, the desktop app running on the same computer, and **Allow the ChatDesk CLI to access my signed-in session** switched on in Settings. It works with the app hidden in the tray. It uses the regular web interface, without Google Chat API setup, OAuth app registration, or a separate browser login.

Run directly with **npx**:

```sh
npx --package=https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.2/chatdesk-cli-0.3.2.tgz chatdesk-cli --help
```

Or install globally with **npm**:

```sh
npm install -g https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.2/chatdesk-cli-0.3.2.tgz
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

[MIT License](LICENSE)
