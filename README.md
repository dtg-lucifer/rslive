# rslive

A minimalist, transparent, Vim-keybound **YouTube Live Chat TUI** built in Rust (`ratatui` + `tokio`). Available for
both **Linux** and **Windows** (PowerShell / Windows Terminal).

> MacOS support is not officially tested, but it should work in iTerm2 / Terminal.app with `brew install rust` and `cargo build --release`.

Designed for streamers and terminal power users who want a clean, clutter-free live chat overlay that sits comfortably in a transparent terminal window—with **Space** to pause/resume scrolling, full Vim navigation, live moderation/replies, mention toasts, and a strict **200-message** in-memory cap.

---

## Screenshots

| Live Chat View                                                        | Settings Popup (`?`)                                                  |
| --------------------------------------------------------------------- | --------------------------------------------------------------------- |
| ![rslive live chat view](screenshots/2026-12-28%2017-40-25_satty.png) | ![rslive settings popup](screenshots/2026-12-28%2017-40-36_satty.png) |

---

## Live Chat Format & Visuals

Messages render on a fully transparent terminal canvas (`Color::Reset`) using a clean `TIMESTAMP @USERNAME ➝ MESSAGE` layout in **12-hour** local time:

```text
 building a youtube tui in rust  thesolodevpiush      14/m  4.3K watching  128 msgs  ● LIVE
────────────────────────────────────────────────────────────────────────────────────────────
 📌 Answering questions about Rust & Neovim  (M unpin)
┌──────────────────────────────────────────────────────────────────────────────────────────┐
│  SUPER CHAT   $10.00  @bigfan ➝ keep going with the stream!                              │
└──────────────────────────────────────────────────────────────────────────────────────────┘
                                                  ┌─ @ MENTION  @alice ────────────────────┐
 08:14 PM @moduser  MOD  ➝ welcome everyone!      │ hey @thesolodevpiush what's the theme  │
 ┃ 08:15 PM @alice  ?  ➝ what crate is this?      └────────────────────────────────────────┘
 ┃ 08:16 PM @fan  @  ➝ hey @thesolodevpiush check this out!
 08:17 PM @bob ➝ just vibing 🔥
 ┃ 08:18 PM @member ★ became a new member
────────────────────────────────────────────────────────────────────────────────────────────
 Space pause  j/k scroll  J/K select  m reply  Q/s/w filters  / search  ? settings  q quit
```

### Visual Highlights (Normal Mode)

- **Questions (`?`)**: Highlighted with a crisp bright-blue blockquote left border (`┃`) for instant scanning without messy row backgrounds.
- **Mentions (`@`)**: Highlighted with an orange left border (`┃`), an orange `@` badge, and a 6-second floating `@ MENTION` toast in the top-right corner.
- **Super Chats / Stickers / Memberships**: Left-accented `┃` cards (`GOLD` / `CYAN` / `GREEN`) plus a bordered sticky alert banner at the top for 25 seconds.
- **Badges & Colors**: Deterministic per-author handle colors and compact `OWNER`, `MOD`, `MEMBER`, and `✓` badges.
- **Memory Bound**: Retains at most the latest **200 messages** in memory (`messages` and `paused_queue` both evict older items automatically).

---

## Two Modes

| Mode                               | Auth Required                             | Features                                                                                                                                                                                                                            |
| ---------------------------------- | ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Normal mode** (default)          | `secret.json` (Google OAuth / API key)    | Full streamer toolkit: mentions, toasts, question borders, `Q`/`s`/`w` filters, `m` reply, `x`/`dd` delete, `T` timeout, `B` ban, `M` pin, `D`/`A` alerts, `?` live settings popup, `config.json` live reload, `--log` JSONL export |
| **InnerTube mode** (`--innertube`) | **None** (zero-config, like `pytchat-ng`) | Pure read-only chat viewer with Vim navigation, pause/resume, search, and URL switching; all streamer/moderation tools disabled                                                                                                     |

---

## Installation

### Quick Install (Linux)

Run the install script with `curl` to pull the latest Linux release, verify its SHA-256 checksum, and install it as `rslive` in `/usr/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.sh | bash
```

The installer automatically picks the right artifact for your system:

- **Debian / Ubuntu-based distros** (`x86_64` / `arm64`): downloads and installs the `.deb` package (`rslive_<version>_<amd64|arm64>.deb`) via `dpkg` (installs `/usr/bin/rslive`).
- **Other Linux distros** (Arch, Fedora, openSUSE, etc.) or custom `--dir` / `INSTALL_DIR`: downloads the `.tar.gz` binary archive and installs the binary as `$INSTALL_DIR/rslive` (defaults to `/usr/bin/rslive`).

Optional installer overrides:

- **Install without `sudo` into a custom directory** (ensure the directory is in your `$PATH`):
  ```bash
  curl -fsSL https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.sh | INSTALL_DIR="$HOME/.local/bin" bash
  ```
- **Install a specific release version**:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.sh | RSLIVE_VERSION="v1.1.0" bash
  ```

### Quick Install (Windows PowerShell)

Run this command in **PowerShell** (uses Windows' built-in `irm` / `Invoke-RestMethod`, available on all Windows 10 & 11 machines) to download the latest Windows (`x86_64`) release, verify its SHA-256 checksum, install `rslive.exe` into `%LOCALAPPDATA%\Programs\rslive`, and add it to your User `PATH`:

```powershell
irm https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.bat -OutFile "$env:TEMP\install-rslive.bat"; if ($?) { & "$env:TEMP\install-rslive.bat"; Remove-Item "$env:TEMP\install-rslive.bat" -Force }
```

Other downloader options (if you prefer):

- **PowerShell `wget` alias** (`Invoke-WebRequest`):
  ```powershell
  wget -UseBasicParsing https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.bat -OutFile "$env:TEMP\install-rslive.bat"; if ($?) { & "$env:TEMP\install-rslive.bat"; Remove-Item "$env:TEMP\install-rslive.bat" -Force }
  ```
- **`curl.exe`** (built into Windows 10 1803+ & Windows 11; works in PowerShell):
  ```powershell
  curl.exe -fsSL https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.bat -o "$env:TEMP\install-rslive.bat"; if ($?) { & "$env:TEMP\install-rslive.bat"; Remove-Item "$env:TEMP\install-rslive.bat" -Force }
  ```
- **Command Prompt (`cmd.exe`)**:
  ```bat
  curl.exe -fsSL https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.bat -o "%TEMP%\install-rslive.bat" && "%TEMP%\install-rslive.bat" && del "%TEMP%\install-rslive.bat"
  ```

_(Note: `rslive` is not published on `winget` yet; if you want standalone GNU `wget` on Windows, you can install it with `winget install JernejSimoncic.Wget`.)_

After installation:

- Open a new PowerShell window (or refresh `PATH` in the current one with `$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')`) and run `rslive`.
- For **Normal mode**, place your `secret.json` in one of:
  1. `%APPDATA%\rslive\secret.json` _(recommended on Windows)_
  2. `%USERPROFILE%\.config\rslive\secret.json`
  3. `%LOCALAPPDATA%\Programs\rslive\secret.json` _(same folder as `rslive.exe`)_
  4. `.\secret.json` _(current working directory)_

Optional Windows installer overrides:

- **Install to a custom directory** (also added to User `PATH`):
  ```powershell
  $env:INSTALL_DIR="C:\tools\rslive"; irm https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.bat -OutFile "$env:TEMP\install-rslive.bat"; if ($?) { & "$env:TEMP\install-rslive.bat"; Remove-Item "$env:TEMP\install-rslive.bat" -Force }
  ```
- **Install a specific release version**:
  ```powershell
  $env:RSLIVE_VERSION="v1.2.0"; irm https://raw.githubusercontent.com/dtg-lucifer/yt-rschat/master/install.bat -OutFile "$env:TEMP\install-rslive.bat"; if ($?) { & "$env:TEMP\install-rslive.bat"; Remove-Item "$env:TEMP\install-rslive.bat" -Force }
  ```

### Manual Release Download (Linux & Windows)

Download the artifact for your system from the [Releases](https://github.com/dtg-lucifer/yt-rschat/releases) page:

- **Debian / Ubuntu (`.deb`):**
  ```bash
  sudo apt install ./rslive_*_amd64.deb   # or _arm64.deb
  ```
- **Generic Linux (`.tar.gz`):**
  ```bash
  tar -xzf rslive-v*-linux-*.tar.gz
  sudo install -m 0755 rslive /usr/bin/rslive
  ```
- **Windows (`x86_64`, `.zip`):**
  1. Download `rslive-v*-windows-x86_64.zip` from [Releases](https://github.com/dtg-lucifer/yt-rschat/releases).
  2. Extract `rslive.exe` into a folder on your `PATH` (or run `.\rslive.exe` directly from PowerShell / Windows Terminal).
  3. For Normal mode, place `secret.json` in `%APPDATA%\rslive\secret.json` (recommended), `%USERPROFILE%\.config\rslive\secret.json`, next to `rslive.exe`, or in your current directory (`.\secret.json`). `.token.json` is saved in the same folder as `secret.json`.

### Build from source

**Prerequisites:**

- [Rust](https://rustup.rs/) (edition 2024 / `rustc 1.88+`)
- _(Optional, Linux)_ `notify-send` (`libnotify`) if you want desktop notifications via `--notify-mention` / `--notify-superchat`

```bash
git clone https://github.com/dtg-lucifer/yt-rschat.git
cd yt-rschat
cargo build --release
```

The compiled binary will be at `./target/release/rslive`. To install it onto your `$PATH` as `rslive`:

```bash
sudo install -m 0755 ./target/release/rslive /usr/bin/rslive
```

---

## Getting Your Google `secret.json` (for Normal Mode)

If you only want to read public chat with zero setup, skip this section and run with `--innertube`.
For **Normal mode** (sending replies, deleting/moderating messages, auto-detecting your channel handle, and all streamer tools), create a Desktop OAuth Client ID once:

1. **Create a project & enable the API**
   - Open [Google Cloud Console](https://console.cloud.google.com/).
   - Click the project selector at the top left → **New Project** (e.g. `rslive`) → **Create**.
   - Go to **APIs & Services → Library**, search for **YouTube Data API v3**, and click **Enable**.

2. **Configure Google Auth Platform (OAuth Consent Screen)**
   - In the left sidebar, open **Google Auth platform** (or **APIs & Services → OAuth consent screen**) and click **Get Started** if prompted.
   - **App Information**: Enter `rslive` and pick your Gmail as support email → **Next**.
   - **Audience**: Choose **External** → **Next**. _(Personal Gmail accounts leave the app in Testing mode, which is private to your test users—no app verification needed.)_
   - **Contact Information**: Enter your Gmail → **Next**, agree to the policy → **Create**.
   - **Add yourself as a Test User**: Open **Audience** in the left menu → **Test users** → **+ Add users** → add your Gmail → **Save**.
   - **Add Scope**: Open **Data Access** → **Add or remove scopes** → search `youtube.force-ssl` → check `.../auth/youtube.force-ssl` → **Update** → **Save**.

3. **Create & download `secret.json`**
   - Open **Clients** (or **APIs & Services → Credentials → + Create Credentials → OAuth client ID**).
   - Set **Application type** to **Desktop app**.
   - Name it (e.g. `rslive-desktop`) → **Create**.
   - Click **Download JSON** and save it as `secret.json`:
     - **Linux**: `~/.config/rslive/secret.json` (or `./secret.json`, or in the same directory as the `rslive` binary):
       ```bash
       mkdir -p ~/.config/rslive
       mv ~/Downloads/client_secret_*.json ~/.config/rslive/secret.json
       ```
     - **Windows**: `%APPDATA%\rslive\secret.json` (or `%USERPROFILE%\.config\rslive\secret.json`, `./secret.json`, or the same folder as `rslive.exe`):
       ```powershell
       New-Item -ItemType Directory -Force -Path "$env:APPDATA\rslive" | Out-Null
       Move-Item "$env:USERPROFILE\Downloads\client_secret_*.json" "$env:APPDATA\rslive\secret.json"
       ```

On your first Normal-mode launch, `rslive` opens your browser once for Google sign-in and caches the refresh token in `.token.json` (`0600` permissions on Unix) in the same directory as `secret.json`. Both `secret.json` and `.token.json` are gitignored.

_(Note: If you put `{"api_key": "YOUR_KEY"}` in `secret.json` instead of OAuth, reading works without a browser login, while sending/deleting/banning remain disabled because YouTube requires OAuth for write actions.)_

---

## Usage

### Normal mode (with `secret.json`)

```bash
rslive --url "https://www.youtube.com/watch?v=VIDEO_ID"
```

With optional streamer flags:

```bash
rslive \
  --url "https://www.youtube.com/@yourhandle/live" \
  --mention "@myname,myname" \
  --ignore-users nightbot,streamelements \
  --notify-mention \
  --bell \
  --log ./stream-chat.jsonl
```

### Zero-config read-only mode (`--innertube`)

```bash
rslive --innertube --url "https://www.youtube.com/watch?v=VIDEO_ID"
```

Accepted `--url` inputs: `watch?v=...`, `youtu.be/...`, `/live/...`, `/shorts/...`, `/embed/...`, `@handle/live`, or a bare 11-character video ID.

### CLI Options

| Flag                    | Description                                                                                                                                                                               |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-u, --url <URL>`       | YouTube live stream URL or 11-char video ID                                                                                                                                               |
| `-s, --secret <PATH>`   | Path to Google Cloud `secret.json` (defaults to `./secret.json`, `<binary-dir>/secret.json`, `$HOME/.config/rslive/secret.json`, or `%APPDATA%\rslive\secret.json` on Windows)            |
| `-t, --token <PATH>`    | Path to cached OAuth token JSON (defaults to `.token.json` in the same directory as `secret.json`)                                                                                        |
| `-c, --config <PATH>`   | Path to persistent `config.json` (Normal mode; defaults to `./config.json`, `<binary-dir>/config.json`, `$HOME/.config/rslive/config.json`, or `%APPDATA%\rslive\config.json` on Windows) |
| `--innertube`           | Zero-config read-only InnerTube mode (disables all streamer/auth tools)                                                                                                                   |
| `--history <N>`         | Max retained chat messages in memory (default & cap: `200`)                                                                                                                               |
| `--mention <NAME>`      | _(Normal mode)_ Highlight & toast messages mentioning these handles/names                                                                                                                 |
| `--ignore-users <LIST>` | _(Normal mode)_ Comma-separated usernames/bots to hide                                                                                                                                    |
| `--pin <TEXT>`          | _(Normal mode)_ Initial pinned note shown at the top of chat                                                                                                                              |
| `--log <PATH>`          | _(Normal mode)_ Append incoming messages as JSONL to disk without holding them in RAM                                                                                                     |
| `--notify-mention`      | _(Normal mode)_ Send desktop notifications (`notify-send`) on mentions                                                                                                                    |
| `--notify-superchat`    | _(Normal mode)_ Send desktop notifications on Super Chats & new members                                                                                                                   |
| `--bell`                | _(Normal mode)_ Emit terminal bell (`\x07`) on mentions or paid/member events                                                                                                             |

---

## Keybindings

### Core Vim Navigation (Both Modes)

| Key                    | Action                                                                                                 |
| ---------------------- | ------------------------------------------------------------------------------------------------------ |
| `Space`                | **Pause / resume** live chat scrolling (incoming messages queue as `+N` without shifting the viewport) |
| `j` / `k` or `↓` / `↑` | Scroll down / up (auto-pauses on scroll up; supports count prefixes like `10j`)                        |
| `Ctrl-d` / `Ctrl-u`    | Scroll half page down / up                                                                             |
| `Ctrl-f` / `Ctrl-b`    | Scroll full page down / up                                                                             |
| `gg` / `G`             | Jump to top / jump to bottom & resume live tailing                                                     |
| `/` then `n` / `N`     | Search messages & jump to next / previous match                                                        |
| `f`                    | Toggle search filter-only mode                                                                         |
| `Esc`                  | Clear search, filters, selection, and dismiss mention toast                                            |
| `t` / `b`              | Toggle timestamps / role badges                                                                        |
| `i` or `o`             | Open URL prompt to connect or switch streams                                                           |
| `c` / `r`              | Clear chat / reconnect                                                                                 |
| `?`                    | Open **Settings** popup (Normal mode) or **Keybindings** (`--innertube` mode)                          |
| `q` / `Ctrl-c`         | Quit                                                                                                   |

### Streamer Tools (Normal Mode Only)

| Key         | Action                                                                        |
| ----------- | ----------------------------------------------------------------------------- |
| `J` / `K`   | Move `▸` selection cursor to next / previous message                          |
| `m`         | Compose & send a chat message (pre-fills `@user ` when a message is selected) |
| `x` or `dd` | Delete the selected message                                                   |
| `T`         | Timeout the selected author for 5 minutes                                     |
| `B`         | Permanently ban the selected author (`[y/N]` confirmation)                    |
| `M`         | Pin / unpin the selected message (or enter a custom note) at the top          |
| `Q`         | Toggle **Questions-only** filter                                              |
| `s`         | Toggle **Super Chats & Members only** filter                                  |
| `w`         | Toggle **Clean / Top Chat** filter (hides 1–2 char & duplicate spam)          |
| `X`         | Hide the selected user for this session                                       |
| `D` / `A`   | Toggle desktop notifications / terminal bell alerts                           |

### Settings Popup (`?` in Normal Mode)

- `j` / `k` or `↓` / `↑`, `gg` / `G`: Navigate settings
- `Space` / `Enter` / `l` / `h`: Toggle the selected setting (or add mention / clear ignored users / clear pin)
- `Tab`: Switch between **Settings** and **Keybindings** tabs
- `?` / `Esc` / `q`: Close popup

---

## Persistent Configuration (`config.json`)

In Normal mode, settings are stored in `config.json` (checked in order: `--config <PATH>`, `./config.json` when `./config.json` or `./secret.json` exists, `<binary-dir>/config.json`, `$HOME/.config/rslive/config.json`, with `~/.config/yt-chat-tui/config.json` as legacy fallback; newly created configs default to `$HOME/.config/rslive/config.json`).

- Every runtime change in the TUI (`t`, `b`, `Q`, `s`, `w`, `M`, `X`, `D`, `A`, settings popup toggles, and last connected URL) is automatically saved to `config.json`.
- Edits made directly to `config.json` on disk are automatically **live-reloaded** into the running TUI every 500ms.

```json
{
  "mentions": ["thesolodevpiush", "@thesolodevpiush"],
  "ignored_users": ["nightbot"],
  "pinned_banner": null,
  "show_timestamps": true,
  "show_badges": true,
  "clean_chat": false,
  "highlight_questions": true,
  "questions_only": false,
  "events_only": false,
  "notify_mentions": false,
  "notify_superchats": false,
  "bell_enabled": false,
  "toast_on_mention": true,
  "last_url": "https://www.youtube.com/watch?v=VIDEO_ID"
}
```
