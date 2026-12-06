Zeus 0.46.0 checks your spelling as you type, moves Channels into the Chats menu, adds Black and Gray accents and keeps every theme readable. It also comes back online after Windows sleep, opens the first chat straight away, and adds a frameless window.

## New

- **Spell check.** Misspelled words get a wavy underline once you move past them. Right-click one for suggestions, **Add to dictionary** or **Ignore**. Links, mentions, everyday chat words like "lol" and other scripts such as Hindi are left alone. Choose English (US), English (UK) or Off under Settings, Chats, Spell check.
- **Channels in the Chats menu.** Click the Chats title to switch to Channels, which shows its unread count. On Channels, right-click the title to mute or unmute every channel.
- **Black and Gray accents.** In Light, Black gives you black bubbles with white text. The accent picker is now frosted glass, and Escape closes only the picker.
- **Frameless window (beta).** Under Settings, General, Experimental, the window buttons hide until your pointer reaches the top, then slide down or appear on their own. It works on Windows, macOS and Linux. On GNOME, Zeus now draws a proper window frame with round corners and GNOME's own buttons.
- **Photos and videos without a frame** in the WhatsApp and Messages looks, as those apps show them now. A captioned photo keeps a thin, even edge.
- **Crop your profile or group photo** in a round cropper before you set it. Drag to move it, and zoom with the slider or a scroll.
- **Message from an info card.** A group member's card now has **Message**, which opens your chat with them.
- **Select and copy text in PDFs.** Drag over the text, double-click a word or press Ctrl+A, then copy with Ctrl+C or the right-click menu.
- **Another key for mentions.** Settings, Chats, Mention people with lets `/`, `+`, `#` or `&` open a group's member list as well as `@`. People you tag now show in bold while you write.
- **@all shows as a mention.** A message that tags everyone, or tags your group in a community, now gives the chat its @ badge.
- **Locked chats can be written to** while the locked folder is open.

## Fixed

- **Back online after sleep.** On Windows, Zeus reconnects within about a minute of waking, even when the connection dropped during sleep. Before, it could stay offline and refuse to send for minutes.
- **The first chat opens at once.** Right after launch, the first chat you open shows its messages straight away instead of after 10 to 40 seconds.
- **Old photos and files download again.** When an old file from your history won't download, Zeus asks your phone to send it again. Your phone needs to be online and still have the file.
- **Copying PDFs** from the right-click menu works on Windows.
- **Setting a locked chats code.** The code field takes typing again, and Zeus confirms when the code is saved.
- **Readable everywhere.** Every theme and accent, in Dark and Light, now meets accessible contrast for text, buttons, links and your own bubbles. Message menus use the chat's colours.
- **Even wallpaper doodles.** The doodles are spread evenly at every density, without clumps or bare patches, and the slider spreads them smoothly.
- **Your draft stays.** Editing a sent message no longer wipes what you were typing. The draft comes back when you finish or cancel the edit.
- **Long drafts.** The text cursor stays in view while a long message scrolls in the text box.
- **The unread count is back on the Windows taskbar.**

## Thanks

Rathnam S ([@RathnamS089](https://github.com/RathnamS089)) made the photo cropper, Message on info cards, PDF text selection, the extra mention keys and the draft and cursor fixes. Pedro Iglesias ([@iglesiaskun](https://github.com/iglesiaskun)) brought back the taskbar count on Windows. Keshav made spell check, the frameless window and the GNOME frame, Channels in the Chats menu, the new accents and contrast work, frameless media, the sleep and first-chat fixes and the rest.

**Full changelog:** [v0.45.0...v0.46.0](https://github.com/ItIsNotKeshav/Zeus/compare/v0.45.0...v0.46.0)
