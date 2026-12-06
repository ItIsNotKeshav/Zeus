<p align="center">
  <img src="docs/assets/images/logo.svg" alt="Zeus logo" width="88" height="88">
</p>

<h1 align="center">Zeus</h1>

<p align="center">
  WhatsApp, native and fast.<br>
  <sub>A lightweight desktop client for Windows, macOS and Linux, written in Rust.</sub>
</p>

<p align="center">
  <a href="https://github.com/ItIsNotKeshav/Zeus/releases/latest"><img src="https://img.shields.io/github/v/release/ItIsNotKeshav/Zeus?label=release&color=24292f" alt="Latest release"></a>
  <a href="https://github.com/ItIsNotKeshav/Zeus/releases"><img src="https://img.shields.io/github/downloads/ItIsNotKeshav/Zeus/total?label=downloads&color=24292f" alt="Total downloads"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-24292f" alt="MIT license"></a>
</p>

<br>

<p align="center">
  <img src="docs/readme/hero.png" alt="Zeus on a MacBook, the same chat in the Light theme on the left and the Dark theme on the right">
</p>

<br>

<p align="center">
  Native, with no browser engine inside &nbsp;·&nbsp; Nine themes, light and dark &nbsp;·&nbsp; Voice and video calls &nbsp;·&nbsp; Chats kept encrypted on your computer
</p>

<p align="center">
  <a href="https://github.com/ItIsNotKeshav/Zeus/releases/latest"><strong>Download</strong></a> &nbsp;·&nbsp;
  <a href="USER-GUIDE.md">User guide</a> &nbsp;·&nbsp;
  <a href="CODE_SIGNING.md">Code signing</a>
</p>

<br>

Zeus links to your phone as a companion device, the way WhatsApp Web does, and
keeps your chats in an encrypted archive on your own computer. It is a fork of
[ZapFast](https://github.com/crmne/zapfast) by
[Carmine Paolino](https://github.com/crmne), with its own themes, call
settings and polish on top.

<details>
<summary><strong>More screenshots</strong></summary>
<br>
<p align="center">
  <img src="docs/readme/chat-dark.png" alt="Dark theme" width="32%">
  <img src="docs/readme/chat-light.png" alt="Light theme" width="32%">
  <img src="docs/readme/chat-dracula.png" alt="Dracula theme" width="32%">
  <img src="docs/readme/chat-catppuccin.png" alt="Catppuccin theme" width="32%">
  <img src="docs/readme/chat-nord.png" alt="Nord theme" width="32%">
  <img src="docs/readme/chat-messages.png" alt="Messages look" width="32%">
  <img src="docs/readme/doodles.png" alt="Travel doodles in the Light theme" width="32%">
  <img src="docs/readme/composer.png" alt="Composer with its attachment menu" width="32%">
  <img src="docs/readme/reactions.png" alt="Reaction picker" width="32%">
  <img src="docs/readme/pdf.png" alt="Built-in PDF reader" width="32%">
  <img src="docs/readme/chat-search.png" alt="Searching a chat" width="32%">
  <img src="docs/readme/contact-info.png" alt="Contact info" width="32%">
  <img src="docs/readme/call-group.png" alt="Group video call" width="32%">
  <img src="docs/readme/setup.png" alt="First-run setup" width="32%">
  <img src="docs/readme/settings-appearance.png" alt="Settings, Appearance" width="32%">
  <img src="docs/readme/settings-chats.png" alt="Settings, Chats" width="32%">
  <img src="docs/readme/settings-notifications.png" alt="Settings, Notifications" width="32%">
  <img src="docs/readme/settings-camera.png" alt="Settings, Calls and voice" width="32%">
  <img src="docs/readme/settings-app-icon.png" alt="Settings, App icon" width="32%">
</p>
<p align="center"><sub>All screenshots use the built-in demo with made-up chats.</sub></p>
</details>

<br>

## Install

| Platform | How |
|---|---|
| **Windows** | Download `zeus-v<version>-x86_64-pc-windows-msvc-setup.exe` from [Releases](https://github.com/ItIsNotKeshav/Zeus/releases/latest). It installs without administrator rights and updates itself. SmartScreen warns once: choose **More info**, then **Run anyway**. |
| **macOS** | Download `zeus-v<version>-macos-universal.dmg` and drag Zeus to Applications. It is not signed by Apple, so the first time, right-click Zeus and choose **Open**. |
| **Linux** | Download the `.deb`, `.rpm`, AppImage or `.tar.gz` for x86_64 or aarch64. The AppImage and `.tar.gz` update themselves. |
| **Source** | `cargo build --release --locked`. Linux needs ALSA, PipeWire and clang headers; every platform needs cmake. |

Only the Windows build is tested by the maintainer. The macOS and Linux builds
come from GitHub Actions and are not yet tried on real machines, so please
report what you find.

## Link your phone

1. Open Zeus. It shows a QR code.
2. On your phone, open WhatsApp, then **Linked devices**, then **Link a device**.
3. Scan the code. Your recent chats appear, and older history loads as you scroll.

Your phone stays the main account, and nothing goes to a server of ours. The
[user guide](USER-GUIDE.md) and the [ZapFast guides](https://zapfast.rocks/)
cover the rest.

## Credits

Zeus exists because of [ZapFast](https://github.com/crmne/zapfast), created
and maintained by **Carmine Paolino** ([@crmne](https://github.com/crmne)) and
its [contributors](https://github.com/crmne/zapfast/graphs/contributors).
The app, its design, and almost all of its code are their work. Please
[star and support the original project](https://github.com/crmne/zapfast).

Zeus also builds on [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust),
[egui](https://www.egui.rs), [fastframe](https://fastframe.dev) and the
libraries in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Disclaimer

Zeus is an unofficial client. It is not affiliated with, endorsed by, or
connected to WhatsApp or Meta. Use it at your own risk: WhatsApp can limit
accounts that use unofficial clients.

## License

MIT. Copyright (c) 2026 Carmine Paolino, and Keshav for the changes in this
fork. See [LICENSE](LICENSE).
