# The office

osada's office is two sets of editors, in the browser and on the computer, for one and the same live
document:

| Files | Editor | Where |
|---|---|---|
| `.docx`, `.xlsx`, `.pptx` | **WordCraft**, **GridCraft**, **DeckCraft** (native apps written in Rust) | in the browser; on the computer as [programs of their own](/desktop/#osada-s-office-on-the-computer) |
| everything else: OpenDocument, macros (`.xlsm`, `.docm`), the old `.doc`/`.xls`/`.ppt`, drawings, CSV, RTF | **LibreOffice** | in the browser |

A `.docx`, `.xlsx` or `.pptx` can be opened in LibreOffice as well: **…** → *open in LibreOffice* in the
editor, or for all of them in **settings → editing documents**.

## Together

Several people edit a document **at the same time**, in a browser or in a window of their own, and
each sees the others' changes and where they are as they happen. There is nothing to merge: what two
people write in one paragraph, one cell's neighbours or one slide is all there. **Undo** takes back
your own changes, not theirs.

The document is saved into the file itself, by itself, a moment after a pause. The file is an ordinary
Word, Excel or PowerPoint file at all times: a program, a sync client or WebDAV may read it, and what
one of them writes while people have it open is taken into the document too.

## Without a connection

- **A file nobody else has** (in your home, not shared) goes on being edited without a connection, and
  opens again without one, if you had it open on that device before. What osada does not have yet is
  kept on the device; the file list says so, and it goes to osada when there is a connection again.
- **A shared file** is read only after a while without a connection, so that nobody writes something
  the others cannot see. It goes on by itself when the connection is back; what you wrote before is
  not lost.
- **Check out** a shared file (**…** → *check out*, in the editor or the file list) to have it for
  yourself for some days, without a connection too. The others read it, and see who has it and until
  when. **Check in** gives it back. Its owner can end somebody else's.

If the file was changed elsewhere while you worked without a connection, both changes are in it
afterwards.

## Comments

A comment made on a file's page in osada (on a phone, by somebody who may only read it) is put into the
document as theirs, at once when it is open somewhere, else when it is opened next.

## Read only

A file you may only read, one that somebody has checked out, or one that is open in a program over
WebDAV opens read only. You see the changes as they are made.

## LibreOffice

The other formats open in **LibreOffice compiled to WebAssembly**, with its whole interface. A file
opens at once: osada draws it as LibreOffice will while LibreOffice loads underneath (about 40 MB
compressed the first time, then the browser keeps it). It saves by itself; what others save meanwhile
is merged: spreadsheets by sheet, row and cell, documents by paragraph and table, presentations and
drawings by slide and shape. In a spreadsheet, cells typed by others show within half a second.
Basic and VBA macros run **only when you say so**.

## Where it comes from

WordCraft, GridCraft and DeckCraft are [ArtCraft](https://github.com/storytold)'s apps, with osada's
part built in. The server's package **osada-office** has them for the browser, **osada-craft** for
[osada desktop](/desktop/). Each osada goes with one version of them. LibreOffice is a site of the
instance, marked `office` (admin → web). Without either, documents open in osada's quick editors.
