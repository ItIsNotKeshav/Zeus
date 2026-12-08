Zeus 0.46.1 is an urgent fix: group messages send again. It also tells you when someone reacts to your messages, quietly.

## New

- **See reactions to your messages.** When someone reacts to one of your messages, the chat list shows it, for example `Sam reacted 😂 to "See you at 6"`, until a newer message arrives. You also get a silent notification: no sound, no flashing and no unread count. Muted, archived and locked chats stay quiet, and with notification content hidden it says only "New reaction".

## Fixed

- **Group messages send again.** Since 7 December, WhatsApp refused messages to some groups with "Message not sent: received a server error response". Zeus now looks up members the way WhatsApp Web does, so group messages go through.
- **Saving a selection waits for every file.** When some selected photos or files were still downloading, Save used to keep only the finished ones and clear the selection. It now waits until every file is ready.
- **The @ badge lines up** with the unread count beside it in the chat list.

## Thanks

Rathnam S (@RathnamS089) fixed sending to groups and lined up the @ badge. Keshav (@ItIsNotKeshav) made the reaction previews and fixed saving a selection.

**Full changelog:** [v0.46.0...v0.46.1](https://github.com/ItIsNotKeshav/Zeus/compare/v0.46.0...v0.46.1)
