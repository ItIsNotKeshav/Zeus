Zeus 0.45.0 brings sound stickers, your own stickers made from pictures and videos, and WhatsApp lists that stay in step with your phone. Locking is a click away, the first sync is lighter, and a long round of fixes from upstream ZapFast is in.

## New

- **Sound stickers.** Stickers that carry a sound now show a speaker badge and play when you click them, instead of saying "Unsupported message". Older ones you already had get their sound too.
- **Make your own stickers.** The "+" tile at the start of the sticker picker turns a picture, a GIF or a video into a sticker. Crop it, trim an animation or video to up to 10 seconds, and add a sound from the video or from a file. Stickers with a sound arrive as sound stickers.
- **Your WhatsApp lists, on your computer.** The lists on your phone (Business labels) show up as labels in Zeus, and changes on either side reach the other. Labels you made only in Zeus stay on this computer, marked apart from the phone's.
- **Lock Zeus with one click.** With App lock on, a padlock beside New chat locks Zeus at once. It can also lock itself after 1, 5, 10, 15 or 30 minutes, or an hour.
- **Share recent history with new group members.** When you add people to a group, Zeus asks whether to share the recent messages with them.
- **Scheduled messages (beta).** Under Settings, General, Experimental: write a message, pick a time, and Zeus puts it back in the chat's text box and reminds you to send it. Zeus never sends on its own.
- **Save many at once.** Select messages and save their photos, videos and files together from the selection bar. The right-click menu can copy PDFs and other attachments.
- **Save stickers as WebP or PNG** from a sticker's menu.
- **2.5x voice messages**, from the message menu or a chat's speed setting.
- **Hide call buttons.** Settings, Chats can hide the call and video buttons from chat headers.
- **Date separators on one line**, with the day and time together.
- **Polls in every form.** Quizzes and polls with an end time or hidden voters now show as polls.
- **Calls ask before you join.** A call link asks first instead of joining at once.
- **Links in group descriptions** open when you click them.

## Fixed

- **Notifications on Windows.** A message in the open chat now makes a sound and a notification while Zeus is behind another window, and a locked Zeus notifies too (without showing the message).
- **Sharp windows.** A Zeus window left open but unfocused, say on a second screen, no longer turns blurry after a minute.
- **Less memory.** The frosted glass lets its graphics memory go while Zeus is minimized or idle, and the PDF viewer keeps only what the window shows.
- **A lighter first sync.** Search indexing waits until a big history sync has filed, so linking and catching up go faster.
- **The lock screen settles.** It no longer replays its entrance every half second, and pressing Enter while setting a password moves to the next field.
- **Your proxy sign-in is safer.** The user name and password are kept in your system's keyring, not in the settings file.
- **Deleting a message removes its files**, unless a forward still uses them.
- **Read receipts for edited messages** count for the message.
- **Pasting.** Attachments paste through the native Wayland clipboard, Omarchy's Super+V stages a file once, and what you copied stays pasteable after Zeus closes to the tray.
- **Typing.** AltGr+Q types again on keyboards that need it, and long text in a one-line field stays on one line.
- **Small things.** Starred messages are dated by when they were sent, contacts named by a hidden number show their profile name, links keep their tildes, a contact card shows the number its buttons use, the typing dots stay smooth without extra work, a disappearing-timer change is accepted, the peer's video keeps moving when they switch cameras, and a clip pauses when another program opens it.
- **Macs.** The Dock icon is the same size as its neighbours.
- **Windows.** Zeus starts hidden at login even when Windows holds the old port.

## Thanks

Alexander ([@revunix](https://github.com/revunix)) made 2.5x playback, hiding call buttons, saving stickers, the sharper unfocused window, the Dock icon and the lock intervals. Pedro Iglesias ([@iglesiaskun](https://github.com/iglesiaskun)) fixed notifications on Windows. Rathnam S ([@RathnamS089](https://github.com/RathnamS089)) made scheduled messages and trimmed the PDF viewer's memory, and Pratyaksh Mehrotra ([@pratyakshm](https://github.com/pratyakshm)) made the PDF viewer render less. Many fixes come from upstream [ZapFast](https://github.com/crmne/zapfast) by Carmine Paolino ([@crmne](https://github.com/crmne)), with contributions there from thiagopires168, Omar Gonzáles Díaz, Edson Boldrini, Matheus, TypowyPiteR, Diego Torres, Otávio Linden, enes yıldız, microgod and simonbbby. Keshav made sound stickers, the sticker creator, phone lists, the lock button and the memory and sync work.

**Full changelog:** [v0.44.1...v0.45.0](https://github.com/ItIsNotKeshav/Zeus/compare/v0.44.1...v0.45.0)
