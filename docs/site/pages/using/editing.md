# Editing

**edit** changes a file in the browser. Every editor in osada **saves by itself**, a moment after
you stop typing, and **takes in what others save** meanwhile: when two people change one file,
osada merges both changes (a three-way merge) instead of letting one overwrite the other.

| what | the editor |
|---|---|
| Markdown | text and preview side by side (edit, split, preview); references to wiki articles |
| text, code | a plain text editor |
| CSV | a table: columns, rows, cells (the default width of columns in settings) |
| rich text (rtf) | a word processor of osada's own |
| documents, spreadsheets, presentations, drawings (odt, docx, ods, xlsx, xlsm, odp, pptx, odg …) | [the office](/using/office), or the quick editors |

ctrl+s saves at once.

## The office or the quick editors

In **settings → editing documents** you choose where documents open, for this browser:

- **in the office**: LibreOffice in the browser, everything it has, macros too. It needs a big
  screen and 2 GB of memory;
- **in the quick editors**: light, for phones and small changes. They edit odt, ods, odp and rtf;
  other formats become a copy next to the file.

Both save by themselves and take in what others save. The file's page offers the other one too
(**edit** / **quick edit**).

## When someone else changed it

The editors merge what others saved while you were editing, and show it. When both of you changed
the very same place, osada says so before anything is overwritten.

## Locked files

A file that someone has open in a program on their computer (the [desktop app](/desktop/), a
[WebDAV](/using/webdav) program) is locked: osada says who has it and where, and opens it read only
until they close it.
