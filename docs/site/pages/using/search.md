# Search

**search** (on the start page, in the header, and as a metaplace in files) looks through **every
file you may open**:

- your home and your group folders;
- what others shared with you, here and with your groups;
- what is shared with everyone on this instance.

Each person's search covers what that person may open, nothing else. SFTP storage is not searched.

## How to search

Type a few words and press Enter. **how to search**:

| how | what it finds |
|---|---|
| **in names** | every word somewhere in the name |
| **in names and contents** | words of the name or of the text in the file. A word finds what starts with it, `"an exact phrase"` finds the phrase, `-word` leaves out what has it. Accents do not matter |
| **regular expression, in contents** | a regular expression over the text of each file (and its name), such as `invoice\s+\d+` or `^total` |

**match case** keeps upper and lower case as typed (for regular expressions).

Narrow it down with:

- **where to look**: everything I may open, mine and my groups', shared with me, or shared with
  everyone on this instance;
- **kind**: documents, spreadsheets, presentations, PDF, text, pictures, audio, video, archives,
  folders, other;
- **classification**: any, not classified, classified, or one level.

Each hit shows the name, where it is and whose, its classification, and for contents the words
around the match. A click opens it. With nothing typed, the page lists what is shared with everyone.

## What is read out of files

The search keeps an **index** of names and of the text in files:

- Word, Excel (also with macros, `.xlsm`) and PowerPoint, OpenDocument texts, spreadsheets,
  presentations and drawings, RTF;
- plain text, Markdown, HTML, CSV, code, calendars, contacts, mail files;
- PDF: osada reads their text itself (since 0.3.25). A PDF it cannot read, such as a scan with no
  text in it, is found by its name only; if the server has `pdftotext` (the package
  `poppler-utils`), osada tries that too.

Text is read from office files and PDFs up to 64 MB and from plain text up to 8 MB, and up to 2 MB
of text is kept from each. A change shows in the
search within moments; the whole index is checked every 15 minutes.

## When it is slow

A regular expression reads the text of every file you may open. On a big instance the page may
stop after 8 seconds and say **more: narrow it down**: pick a place, a kind or more words.
