# Chatwoot Desktop

**English** · [Português (Brasil)](docs/README.pt-BR.md)

An unofficial desktop client for Chatwoot agents on Linux and macOS, with experimental Windows x64 support. Track the queue, reply to customers and leave private notes in a dedicated interface built with Vue 3, Rust and Tauri 2.

**Use a test account to try pre-releases.** The interface is in Brazilian Portuguese. The compatibility target is Chatwoot 4.20.3. In **Detalhes do contato**, select the pencil next to the name. Enter saves the name in Chatwoot for all conversations with that contact; Esc cancels.

## Download and open

Choose a version from the [release list](https://github.com/andersonrfsilva/chatwoot-desktop/releases) and open **Assets**. If the package you need is missing, [build it from source](#build-and-run). The **Source code** archives do not contain the app.

In the filenames below, `<tag>` is the release tag, including the leading `v`.

| Platform | File and instructions |
| --- | --- |
| Linux x64 (portable) | In the file properties for `Chatwoot-Desktop-<tag>-linux-x64.AppImage`, allow execution as a program, then open the file. |
| Linux x64 (Debian/Ubuntu) | Open `Chatwoot-Desktop-<tag>-linux-x64.deb` in your package installer, install it and launch **Chatwoot Desktop** from the applications menu. |
| macOS (Intel and Apple silicon) | Extract `Chatwoot-Desktop-<tag>-macos-universal.zip`, move the `.app` to **Applications** and open it in Finder. |
| Windows x64 (experimental) | Install the Microsoft Edge WebView2 Runtime if needed. Extract all of `Chatwoot-Desktop-<tag>-windows-x64.zip` and run `chatwoot-desktop.exe` from the extracted folder. Keep `WebView2Loader.dll` beside the executable if included. |

The packages are not signed for distribution or notarized by Apple. Each package has a `.sha256` file beside it. Download both into the same folder and run `sha256sum -c <file>.sha256` on Linux, `shasum -a 256 -c <file>.sha256` on macOS, or compare `Get-FileHash <file>` with the file content in Windows PowerShell. A match proves the download is the file attached to the release, not who built it. Your operating system may block them. Verify the download source and follow your organization's security policy. Automatic updates are off by default. Check [all releases](https://github.com/andersonrfsilva/chatwoot-desktop/releases) for manual updates.

![Open sidebar showing the demo account, navigation and agent profile](docs/screenshots/barra-lateral.webp)

*Screenshots use fictional data from the local preview.*

## First sign-in

You need an agent account with an email address and password. Chatwoot must run at the root of an HTTPS origin with a valid certificate and support secure WebSocket connections at `/cable`. There is no dedicated SSO flow.

1. On **Escolher servidor** (choose server), enter only the origin, such as `https://support.example.org`. Omit account and conversation paths.
2. Select **Verificar endereço** (check address). Verify the domain and port before selecting **Confirmar e reiniciar** (confirm and restart).
3. After restart, check the destination again. Enter your agent email and password, not an integration token. Select **Entrar** (sign in) and complete two-factor authentication if prompted.
4. Open a test conversation in the queue. Check the history and active account before sending your first message.

To change servers, resolve pending sends, select **Sair da conta** (sign out), then **Trocar servidor** (change server) on the sign-in screen.

## Working with conversations

- **Queue:** click the unread total to move unread conversations to the top of the current page without hiding read conversations. Click again to restore the original order.
- **Font size:** under **Configurações**, drag **Tamanho da fonte** (80–150%). Use Ctrl with +, − or 0 to enlarge, reduce or reset. On macOS, use ⌘. Changes apply immediately and are saved on this computer.
- **Messages:** choose **Resposta** to reply to the customer or **Nota privada** to write to your team. Check the mode before sending.
- **Formatting:** select text and use the toolbar for bold, italics, strikethrough, code, lists or quotes. The editor sends WhatsApp markers as text. Other channels may display the markers literally.
- **WhatsApp reactions:** on API inboxes with a compatible bridge and `additional_attributes.wa_reactions: 1`, choose a reaction on a message, change it or remove it. A request is not a delivery confirmation. Check WhatsApp before retrying an unconfirmed request. Reactions are shared by agents using the same WhatsApp number and reflect events in the loaded history.
- **Avatars:** the queue, conversation and contact details show a contact photo when available from the Chatwoot server. Initials appear if a photo cannot be loaded.
- **Your messages:** hover or use Tab to reach **Editar mensagem** or **Apagar**. Editing copies only the text. Once Chatwoot accepts the new message, the app requests deletion of the original and its attachments. Deleting may not remove the recipient’s copy.
- **Attachments:** use **Anexar** to select a JPEG, PNG or PDF. Audio recording stops automatically after 2 minutes. You can review a valid recording before sending it. Uploads and downloads stream in chunks up to **40 MiB per file**. Your server or channel may impose a lower limit. Image and audio previews are limited to 5 MiB. Active Storage must serve files from the Chatwoot origin. The app rejects redirects to external storage.
- **Video streaming:** MP4 and WebM playback can exceed the download limit when storage honors HTTP byte ranges. If the server ignores ranges, the app can still load videos up to 5 MiB. On Linux, H.264 playback may require the GStreamer libav plugin.
- **Media previews:** JPEG and PNG images, WebP stickers and MP4 and WebM videos load automatically as you scroll them into view. Click a preview to fill the app window. Use **+** and **−** to zoom images or the player controls for video. Press **Esc** to return to the conversation. Video playback depends on system codecs.
- **Unconfirmed sends:** check history and delivery status before retrying. If the server received the message, resending it can create a duplicate.

![Dark theme with unread conversations first and a team-only private note in progress](docs/screenshots/nota-privada.webp)

### Resume work after switching accounts

Select **Mostrar barra lateral** (show sidebar) to check the active account and access **Conversas** (conversations), **Avisos** (alerts) and **Configurações** (settings).

Finish sending or remove attached media before switching accounts. When you return, the app tries to restore your search, queue (up to five page advances), conversation, reply draft and private note draft. Restoring the reading position depends on how much history has loaded.

![Light theme showing the queue, an open conversation and contact details](docs/screenshots/atendimento.webp)

If a quoted message is missing from the loaded history, **you cannot send the reply yet**. Select **Carregar mensagens anteriores** (load earlier messages) until the original appears. The app restores the quote automatically. To reply without it, remove the pending quote.

## Sessions and privacy

**Closing the window leaves the app running.** Select **Sair do aplicativo** to quit. On a shared computer, select **Sair da conta** to sign out before leaving.

| Data | What stays on this computer |
| --- | --- |
| Session | Select **Manter sessão neste computador** (stay signed in) only on a trusted device. It requires Secret Service on Linux, Keychain on macOS or Credential Manager on Windows. Without a credential store, quitting ends the session. |
| Search, queue position, conversation and drafts | The app keeps this context in memory. Signing out, losing the session or quitting clears it. |
| Preferences and pending sends | Theme, filters and panel preferences may persist across restarts. Local pending-send notices store identifiers, message type and a history reference, not the message text or file. |
| Downloads | Files remain in Downloads after sign-out. Delete them separately when no longer needed. |

Under **Alertas desta conta** (account alerts), **Origem dos alertas** (alert source) offers every incoming message, **Avisos do Chatwoot** (Chatwoot notices: assignment, mention, new conversation and missed SLA, following the push notifications checked in your Chatwoot profile), or both without repeating the same message. Content previews stay off by default: leave **Mostrar prévia do conteúdo na tela** (show content previews) unchecked if others can see your notifications.

## Build and run

Install the [Tauri 2 native prerequisites](https://v2.tauri.app/start/prerequisites/), stable Rust with edition 2024 support, Node.js 24 or a newer LTS and pnpm 10. On Linux, include WebKitGTK 4.1 and AppIndicator support. On macOS, install the Xcode command line tools. On Windows x64, use Rust MSVC, Visual Studio Build Tools with **Desktop development with C++**, and the Microsoft Edge WebView2 Runtime.

From the repository root, install dependencies and build a local executable without an installer:

```sh
pnpm install --frozen-lockfile
cargo fetch --locked --manifest-path src-tauri/Cargo.toml
pnpm tauri build --no-bundle -- --locked
./src-tauri/target/release/chatwoot-desktop
```

In Windows PowerShell, replace the last line with `.\src-tauri\target\release\chatwoot-desktop.exe`. The standalone Windows executable does not support automatic updates.

On Windows, the app registers as a notification sender for the current user at startup without creating a shortcut. The first permission check may require a silent registration notification with no conversation content. The app removes it immediately. If alerts are blocked, check **Settings → System → Notifications**. The client does not change Windows permissions.

On first launch, look for **Escolher servidor**. Use `pnpm tauri dev` for development with native integration. Running `pnpm dev` alone starts only the web preview, without native authentication.

### Development checks

With dependencies and Clippy installed, run from the repository root:

```sh
pnpm typecheck
pnpm lint
pnpm test
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

Use only fictional data in automated tests.

To test standalone Windows notifications in an interactive session with notifications and history enabled, run `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib unpackaged_toast_history -- --ignored --nocapture`. Do not click the test notification. The test uses a temporary identity and checks that the notification appears in history and disappears after cancellation.

## Report issues safely

For ordinary bugs, open an issue with the client revision, operating system, Chatwoot version, steps to reproduce using fictional data, and expected and actual results. Remove internal addresses, names, contact details, messages, attachments, cookies, tokens and authentication codes from screenshots and logs.

For suspected vulnerabilities, do not post reproduction steps publicly. Use **Security → Report a vulnerability** on GitHub if available. Otherwise, ask the maintainer for a private channel without disclosing details.

## License

No license has been selected. Publishing the source code does not by itself grant permission to redistribute it.
