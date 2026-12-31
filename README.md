<p align="center"><strong>English</strong> · <a href="README.pt-BR.md">🇧🇷 Português (PT-BR)</a></p>

<p align="center">
  <img src="packaging/icons/hicolor/scalable/apps/zync.svg" width="96" alt="">
</p>

<h1 align="center">Zync</h1>

<p align="center">
  <strong>Your Google Drive as a folder on Linux.</strong><br>
  Files show up right away and only take up space when you open them.
</p>

<p align="center">
  <a href="https://github.com/sincro8/zync/releases"><img src="https://img.shields.io/github/v/release/sincro8/zync?include_prereleases&label=release" alt="Release"></a>
  <a href="https://github.com/sincro8/zync/actions/workflows/ci.yml"><img src="https://github.com/sincro8/zync/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue" alt="License: GPL-3.0 or later"></a>
</p>

<p align="center">
  <a href="#installation">Install</a> ·
  <a href="#google-oauth-client">Set up</a> ·
  <a href="#using-zync">Use</a> ·
  <a href="#troubleshooting">Troubleshooting</a> ·
  <a href="#development">Develop</a>
</p>

![The Zync window with two accounts](docs/design/slint/screenshots/home-en-light.png)

> [!WARNING]
> Zync is in **alpha**. It writes to your real Drive: start with a test account, or keep another copy of important files.

**Zync is an open-source alternative to Insync** for people who use Google Drive on Linux: free, with a smart local cache, and with code anyone can inspect and improve.

## What it does

- **On-demand files:** your whole Drive appears in `~/Google Drive/<your account>`, and content is downloaded only when you open it.
- **Smart local cache:** only the parts you read are downloaded, and they stay on disk to open quickly next time, even without a network. You set the size limit, and Zync frees space by itself.
- **Direct editing:** save from any program and the file uploads by itself. Without a network, the change waits in a queue.
- **Offline folders:** the ones you choose are kept in full on disk.
- **Several accounts**, with My Drive, shared drives and items shared with you (the latter are read-only).
- **Google Docs:** open in the browser, or appear as read-only Office files.
- **Made for the desktop:** tray icon, preferences window, notifications and a command line.
- **Three languages:** English, Spanish and Brazilian Portuguese.

![The Activity screen](docs/design/slint/screenshots/activity-en-dark.png)

## Installation

You need Linux with systemd and a graphical session, FUSE 3 (`fuse3`) and, preferably, a password vault (KWallet or GNOME Keyring). Zync is developed and tested on Fedora with KDE Plasma on Wayland; it has not been tested on other setups yet.

### Fedora 44 or later (x86_64)

Download the `.rpm` from the [releases page](https://github.com/sincro8/zync/releases) and, in the download folder, run:

```bash
sudo dnf install ./zync-*.rpm
```

### Other distributions: from source

With Rust 1.99 or later, a C/C++ compiler, `cmake` and Python 3:

```bash
git clone https://github.com/sincro8/zync.git
cd zync
scripts/install.sh
```

The script builds Zync and installs it for your user only, in `~/.local`, without asking for root. Its messages are in Portuguese.

## Google OAuth client

Zync does not have its own Google-approved registration yet, so each person creates one, free of charge, **only once**:

1. In the [Google Cloud Console](https://console.cloud.google.com/), create a project and enable the **Google Drive API**.
2. Set up the consent screen as **External** and add your e-mail under **Test users**.
3. Under **Credentials**, create an **OAuth client ID** of type **Desktop app**.
4. Save both values in `~/.config/zync/config.toml`:

   ```toml
   [oauth]
   client_id = "....apps.googleusercontent.com"
   client_secret = "GOCSPX-..."
   ```

### Avoid signing in every week

While the Google app is in "Testing", **every sign-in expires after 7 days**. To avoid that, publish it. For personal use you do not need Google's verification:

1. In the Google Cloud Console, open [Google Auth Platform › Audience](https://console.cloud.google.com/auth/audience) and click **Publish app**. The status must change to **In production**.
2. If the button is disabled, fill in the **Branding** page first. The home page, privacy policy and terms can be links from your own repository or site. Leave the logo empty, since it may require verification.
3. You can ignore the "needs verification" notices.
4. In Zync, choose **Home › the account ⋯ menu › Reconnect**. This is needed even if the account looks connected, because the current sign-in was made in testing mode.

When signing in, Google warns that it has not verified the app. Since the app is yours, click **Advanced** and continue.

The [full guide](docs/06-google-oauth.md) is in Portuguese.

## Using Zync

### Signing in for the first time

1. Open **Zync** from the application menu.
2. Click **Sign in with Google** and authorize it in the browser, keeping the Google Drive permission **checked**. Zync never sees your password.
3. Choose the folder and how Google Docs should appear.
4. Open `~/Google Drive/<your account>` in your file manager.

### Common tasks

| I want to… | How |
|---|---|
| Use a folder without internet | **Offline › Choose folders** and check the folder |
| Limit disk usage | **Preferences › Space for opened files** (10 GB by default). Offline folders are not removed |
| See what is uploading or downloading | **Activity** |
| Pause syncing | **Home › Pause**, or the tray icon menu. The folder stays accessible |
| Add another account | **Home › Accounts › Add** |
| Open Docs in LibreOffice | Choose **Export to Office** for Google Docs in **Preferences** |
| Recover something I deleted | It is in the Drive trash, unless you chose permanent deletion |

**If the same file changes in two places**, nothing is overwritten: your version is uploaded next to it as `name (conflicted copy YYYY-MM-DD).ext`, and Zync tells you.

### Command line

```bash
zync login                                      # sign in with an account
zync status                                     # account states and transfers
zync pin you@gmail.com "My Drive/Projects"      # keep a folder offline
zync unpin you@gmail.com "My Drive/Projects"    # stop keeping it offline
zync pause you@gmail.com                        # pause (resume undoes it)
zync cache clear you@gmail.com                  # free space; offline folders stay
zync config get                                 # show the preferences
zync config set cache_limit_gib 20              # change one of them
zync logout you@gmail.com                       # remove the account from this computer
```

`zync --help` lists every command.

## Troubleshooting

| Symptom | What to do |
|---|---|
| The window shows "Zync is stopped" | `systemctl --user restart zync`. If it persists, check `journalctl --user -u zync` |
| The account asks to reconnect | Click **Sign in with Google** in Home. If it happens every week, see [Avoid signing in every week](#avoid-signing-in-every-week) |
| "Google Drive access was not granted" when signing in | Sign in again and check the Google Drive box on Google's page |
| The folder is stuck after a crash | `fusermount3 -u "$HOME/Google Drive/<your account>"`, then `systemctl --user restart zync` |
| A file does not open without a network | Only files already in the cache or in offline folders open |

To report a bug, open an [issue](https://github.com/sincro8/zync/issues), in English or Portuguese. **Preferences › About › Report a problem** creates a report with versions and logs. Read it before posting: it leaves e-mails out, but the logs may contain other data of yours.

## Uninstalling

- **RPM:** `sudo dnf remove zync`.
- **From source:** `scripts/uninstall.sh`. With `--purge`, it also deletes the configuration, the cache, the tokens and any changes not uploaded yet.

## Roadmap

Zync works only with Google Drive today. Planned, with no dates yet:

- **Microsoft OneDrive** as the next provider, then other cloud storage services;
- Google's verification, so you no longer need to create your own OAuth client;
- faster listing of folders with thousands of items;
- testing on more distributions and desktops.

## Development

Zync is written in Rust: `zyncd` mounts the folder (FUSE) and syncs; the window (Slint) and the `zync` command talk to it over D-Bus.

```bash
cargo build --workspace
scripts/check.sh        # formatting, lint, translations and tests
scripts/rpm.sh          # builds the RPM
```

The technical documentation, in [docs/](docs/README.md), is in Portuguese.

## License

See also the [Privacy Policy](PRIVACY.md) and the [Terms of Service](TERMS.md).

Created by **Thiago Braga Marins Araujo**. Copyright © 2026 Sincro8.

Zync is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License, version 3 or (at your option) any later version, as published by the Free Software Foundation (`GPL-3.0-or-later`). It is distributed in the hope that it will be useful, but **without any warranty**. See [`LICENSE`](LICENSE) for the full text.

The license covers the code, not the trademarks: the Zync and Sincro8 names and logos are not licensed under it. If you distribute a modified version, use another name and logo. Google Drive is a trademark of Google LLC, and Insync is a trademark of its owner; Zync is not affiliated with or endorsed by either.

Third-party components and their licenses are listed in `THIRD-PARTY-LICENSES.txt`, generated by `scripts/licenses.py`, installed with Zync and available under Preferences › About › **Third-party licenses**. The interface uses [Slint](https://slint.dev) under the GPL-3.0.
