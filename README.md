<div align="center">

<img src="docs/readme/hero.png" alt="WhatsApp on your desktop. Without the browser. Zeus on a MacBook: its menus in the menu bar, the chat window with macOS window buttons, and Zeus in the Dock." width="100%">

<br><br>

<a href="https://github.com/ItIsNotKeshav/Zeus/releases/latest"><img src="https://img.shields.io/github/v/release/ItIsNotKeshav/Zeus?style=flat-square&label=release&color=2f7bff&labelColor=0f1115" alt="Latest release"></a>
<a href="https://github.com/ItIsNotKeshav/Zeus/releases"><img src="https://img.shields.io/github/downloads/ItIsNotKeshav/Zeus/total?style=flat-square&label=downloads&color=2f7bff&labelColor=0f1115" alt="Total downloads"></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-9aa3b2?style=flat-square&labelColor=0f1115" alt="MIT license"></a>

### [Download Zeus](https://github.com/ItIsNotKeshav/Zeus/releases/latest) &nbsp;·&nbsp; [Install](#install) &nbsp;·&nbsp; [User guide](USER-GUIDE.md) &nbsp;·&nbsp; [Credits](#credits)

<br>

<a href="docs/readme/demo.mp4"><img src="docs/readme/demo.gif" alt="A 41-second tour of Zeus on a MacBook Pro: searching, switching chats, replying, emoji, GIFs and stickers, group info, shortcuts and themes" width="100%"></a>

<sub>The tour, from the app's own demo with a made-up cast. <a href="docs/readme/demo.mp4">Watch it sharper (MP4)</a>.</sub>

<br><br>

<img src="docs/readme/still-color.jpg" alt="Zeus in the Catppuccin theme on a MacBook with a colourful wallpaper" width="100%">

<img src="docs/readme/lights.png" alt="macOS window buttons: red closes the window, yellow minimises it into the Dock, green goes full screen" width="100%">

<sub>Zeus keeps the Mac's own window buttons over its chat list. Red closes the window (Zeus can wait in your tray), yellow minimises it, green goes full screen.</sub>

<br><br>

<img src="docs/readme/themes.png" alt="Nine themes, any accent: Zeus in Dark and Light, Dracula, Catppuccin and Nord, and with accent-coloured doodles" width="100%">

<br><br>

<img src="docs/readme/features.png" alt="Everything else, too: native, light, keyboard first, in your tray, several numbers, kept on this computer, nine themes, calls that carry" width="100%">

<br><br>

</div>

Zeus is WhatsApp, rebuilt as a real desktop app. There is no browser tab
underneath: every chat, call and sticker is drawn by Zeus itself, in Rust. It
links to your phone as a companion device, the way WhatsApp Web does, and keeps
your chats in an encrypted archive on your own computer. It is a fork of
[ZapFast](https://github.com/crmne/zapfast) by
[Carmine Paolino](https://github.com/crmne).

<sub>The 150 MB and 152 ms in the picture were measured on ZapFast, the app Zeus
is built on: medians of four paired runs on one Linux desktop. Builds with
today's features idle nearer 200 MB.</sub>

## Install

| Platform | How |
|---|---|
| **Windows** | Download `zeus-v<version>-x86_64-pc-windows-msvc-setup.exe` from [Releases](https://github.com/ItIsNotKeshav/Zeus/releases/latest). It installs for your user without administrator rights and updates itself from then on. It is not code-signed, so Windows SmartScreen warns once: choose **More info**, then **Run anyway**. |
| **macOS** | Download `zeus-v<version>-macos-universal.dmg` (Apple Silicon and Intel), open it and drag Zeus to Applications. The app is not signed by Apple, so the first time, right-click Zeus in Applications and choose **Open**. |
| **Linux** | Download the `.deb`, `.rpm`, AppImage or `.tar.gz` for x86_64 or aarch64. The AppImage and `.tar.gz` update themselves; `.deb` and `.rpm` update through a new download. |
| **From source** | Install Rust, then run `cargo build --release --locked`. Linux needs ALSA, PipeWire, and clang headers, and every platform needs cmake. |

Only the Windows build is tested by the maintainer. The macOS and Linux builds
are produced by GitHub Actions and are not yet tried on real machines, so
please report what you find.

## Link your phone

1. Open Zeus. A short setup picks your look, then it shows a QR code.
2. On your phone, open WhatsApp, go to **Linked devices**, and choose **Link a device**.
3. Scan the code. Your recent chats appear, and Zeus asks your phone for older history as you scroll.

Your phone remains the main account, and nothing goes to a server of ours.
The [user guide](USER-GUIDE.md) covers everyday use, and the
[ZapFast guides](https://zapfast.rocks/) cover settings, shortcuts and making
your own theme.

<details>
<summary><b>More screenshots</b></summary>
<br>
<p align="center">
  <img src="docs/readme/chat-dark.png" alt="Zeus's Dark theme" width="49%">
  <img src="docs/readme/chat-light.png" alt="Zeus's Light theme" width="49%">
  <img src="docs/readme/chat-dracula.png" alt="Zeus with the Dracula theme" width="49%">
  <img src="docs/readme/chat-catppuccin.png" alt="Zeus with the Catppuccin theme" width="49%">
  <img src="docs/readme/chat-nord.png" alt="Zeus with the Nord theme" width="49%">
  <img src="docs/readme/chat-messages.png" alt="Zeus with the Messages look" width="49%">
  <img src="docs/readme/doodles.png" alt="Accent-coloured travel doodles" width="49%">
  <img src="docs/readme/composer.png" alt="The composer's attachment and poll menu" width="49%">
  <img src="docs/readme/reactions.png" alt="The reaction picker" width="49%">
  <img src="docs/readme/pdf.png" alt="The built-in PDF reader" width="49%">
  <img src="docs/readme/chat-search.png" alt="Searching a chat" width="49%">
  <img src="docs/readme/settings-appearance.png" alt="Settings, Appearance" width="49%">
  <img src="docs/readme/settings-chats.png" alt="Settings, Chats" width="49%">
  <img src="docs/readme/settings-notifications.png" alt="Settings, Notifications" width="49%">
  <img src="docs/readme/settings-camera.png" alt="Settings, Calls and voice" width="49%">
  <img src="docs/readme/settings-app-icon.png" alt="Settings, the app icon picker" width="49%">
</p>
</details>

## Credits

Zeus exists because of [ZapFast](https://github.com/crmne/zapfast), created
and maintained by **Carmine Paolino** ([@crmne](https://github.com/crmne)) and
its [contributors](https://github.com/crmne/zapfast/graphs/contributors).
The app, its design, and almost all of its code are their work. Please
[star and support the original project](https://github.com/crmne/zapfast).

Zeus also builds on:

- [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust) for the WhatsApp protocol
- [egui](https://www.egui.rs) and [fastframe](https://fastframe.dev) for the interface and desktop integration
- the open-source libraries listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)

The pictures and the tour above come from the app's demo, made by
`scripts/readme-shots.sh` and `scripts/readme-art/`. The MacBooks around them
are Apple product photographs.

## Disclaimer

Zeus is an unofficial client. It is not affiliated with, endorsed by, or
connected to WhatsApp or Meta. Use it at your own risk: WhatsApp can limit
accounts that use unofficial clients.

## License

MIT. Copyright (c) 2026 Carmine Paolino, and Keshav for the changes in this
fork. See [LICENSE](LICENSE).
