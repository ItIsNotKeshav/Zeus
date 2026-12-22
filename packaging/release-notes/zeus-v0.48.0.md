Zeus 0.48.0 reads Word, Excel and PowerPoint files inside the app, keeps popped-out documents together as tabs with split screen, and dresses up for Christmas and New Year. Videos you send now play on phones, and three reported problems with groups, old files and scheduled messages are fixed.

## New

- **Word, Excel and PowerPoint reader.** Click a .docx, .xlsx or .pptx file to read it in Zeus, with the same zoom and header as PDFs. It shows the content rather than the exact page: fonts, page layout, charts and shapes stay in the file's own app, one click away.
- **Find in documents.** Ctrl+F searches Markdown, Word, Excel and PowerPoint files, as it already did PDFs.
- **Documents as tabs.** Popped-out files gather in one window as tabs. Drag a tab to a side to split the screen, resize the panes, or drag it out into a window of its own. The tabs sit in the window's title bar.
- **Open together.** Select several documents in a chat and open them all as tabs of one window.
- **Christmas and New Year look.** Until 7 January, a little snow settles on the message field. Roll it into snowballs, stack three into a snowman, and click it from 27 December for fireworks. It is on by default, and the first card in Settings turns it off.
- **Snowmen for your chats.** Turn on Snowmen in direct chats or Snowmen in groups, under the Christmas card, and the people in the open chat get one that throws a snowball when they write.
- **Share recent messages with new members.** A member's menu in the group's info offers it for 30 days after they join, once per person.
- **Group changes in the chat.** The conversation now says who was added, joined, left or was removed.
- **Schedule message on the Send button.** With the scheduled messages beta on, right-click or hold Send to pick a time. Zeus puts the text back in the box at that time, and you press Send.
- **PDF and Markdown readers share the photo viewer's controls**, with a zoom level you can click and pinch to zoom.
- **Call device picker.** The menu for choosing a microphone, speaker or camera in a call has a new look and opens smoothly.

## Fixed

- **Videos you send play on phones.** A video phones cannot play is converted before it is sent. Windows does this by itself; on macOS and Linux it needs ffmpeg. One that cannot be converted goes as a document.
- **Old files in groups download again.** Zeus now asks your phone for them in the way it expects, and tapping to retry always asks. (#162)
- **Sharing a group's history** works in groups that never shared any before. (#194)
- **Scheduled messages** made on a phone no longer show as unsupported: yours show at once with a clock, and others appear when they go out. (#201)
- **Profile pictures no longer flicker** to initials while you scroll.
- **Calls with iPhones and iPads** no longer show a broken picture with some video streams.
- **The picture-in-picture call window on macOS** behaves better.
- **Safer documents.** Pictures in a Markdown file load only from beside that file, never from another computer, and SVG pictures in documents are not drawn.
- **Long documents scroll steadily**: the page no longer grows while you scroll.

## Changed

- Saving a sticker as a WebP or PNG file is gone from the menus.

## Thanks

Pratyaksh Mehrotra (@pratyakshm) made the call device picker, the macOS picture-in-picture changes and the iPhone and iPad call picture fix. Rathnam S (@RathnamS089) rebuilt the README and its pictures. Keshav (@ItIsNotKeshav) made the document readers and tabs, the Christmas look, the video conversion, the group and download fixes, and the rest. Thanks to [peakyblender1738](https://github.com/peakyblender1738) for reporting the group, download and scheduled message problems.

**Full changelog:** [v0.47.0...v0.48.0](https://github.com/ItIsNotKeshav/Zeus/compare/v0.47.0...v0.48.0)
