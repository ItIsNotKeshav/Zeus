Zeus 0.47.0 opens PDFs in their own windows, reads Markdown files and web articles inside the app, and floats video calls in a picture-in-picture window. Chats now open at once after your computer wakes, and on Windows the title bar is part of the window.

## New

- **PDFs in their own window.** Pop a PDF out of the viewer into a window of its own, at the same page and zoom, and keep chatting beside it. Right-click a PDF to open it in a new window or in your default app.
- **Markdown reader.** Markdown files open in a reader with a **Reader** and **Source** switch. Pictures from the web are named, never fetched.
- **Link reader.** Alt-click a link (Option-click on macOS), or right-click the message and choose **Open in Reader**, to read just the article inside Zeus, without menus, ads or comments. Nothing on the page runs. A plain click still opens your browser, unless you turn on Settings, Chats, Always open links in Reader.
- **Picture-in-picture calls.** When you switch to another window during a video call, the call floats in a small window so you can keep watching.
- **Pinned messages.** Clicking the pinned bar jumps straight to the message, arrows step between pins, and pinned bubbles carry a mark.
- **A built-in title bar on Windows.** The window buttons now sit in the top right in your theme's colours, and the chat list runs to the top of the window.
- **Messages looks like Messages on the Mac.** The Messages theme now matches it more closely, the iMessage bubble style is offered in every theme, and the photo viewer is laid out like Photos.
- **Cancel an attachment** while it is still sending.
- **Control-click opens menus on macOS**, as right-click does.

## Fixed

- **Chats open at once after sleep.** When Zeus is catching up after your computer wakes, opening a chat no longer waits behind the catch-up. Placeholder bubbles show while the first messages arrive.
- **Chats open at once during launch** and while history is still loading.
- **Faster stickers.** Zeus looks for missing favourite stickers once instead of holding up every chat for seconds, and keeps one copy of each sticker on disk instead of one per message.
- **Sound stickers keep their sound** when you send, save or file them from the picker, and they are labelled.
- **Messages sent quickly stay in order.**
- **Clearer video calls.** The other person's picture holds steady and recovers fast when their video glitches, and their voice no longer falls behind. On macOS a call can fill the window under the traffic lights.
- **Messages bubbles** use a deeper shade of your accent instead of turning grey.
- **New chat and New call** open faster with lots of contacts.
- **The composer's plus button** is frosted like the message field, so the wallpaper no longer shows through.
- **PDF and Channels right-click menus** are sized to their labels.

## Thanks

Pratyaksh Mehrotra (@pratyakshm) made picture-in-picture calls and the call picture and sound fixes. Rathnam S (@RathnamS089) made the pinned message jumps, kept sound stickers' sound, brought Control-click menus to macOS and rebuilt the README. Keshav (@ItIsNotKeshav) made the PDF windows, Markdown and link readers, the Windows title bar, the Messages look, faster chat opening and stickers, and the rest.

**Full changelog:** [v0.46.1...v0.47.0](https://github.com/ItIsNotKeshav/Zeus/compare/v0.46.1...v0.47.0)
