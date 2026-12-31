# Chat

**chat** is for everyone signed in: **rooms** with the people you pick, and **direct messages**.

- Messages, edits and who is typing show at once on the other side.
- Unread messages show in the header, in the page's title and on the start page.
- **Pictures and files**: attach them, paste a screenshot, or drop them on the room. A message
  carries up to 10. Pictures show in the message.
- Files up to **5 MB** are kept with the room, for its people only. A bigger file goes into your
  files, into `Chat/<room>`, shared read only with the room's people; the message says where it is.

On a phone you see the rooms or one room at a time; the arrow in a room's title goes back to the rooms.

A room is kept by every node with the role `store`, so chat goes on while one of them is away.
Admin → chat shows the nodes that keep it.
