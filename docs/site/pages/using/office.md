# The office

osada's office is **LibreOffice compiled to WebAssembly**, with its whole interface, running in
your browser. It edits documents, spreadsheets, presentations and drawings: Word, Excel and
PowerPoint files and OpenDocument files alike. osada wraps it in its own toolbar and side panel and
gives it osada's colours by night and by day.

## Opening a file

A file opens **at once**: osada draws it as LibreOffice will (a spreadsheet as Calc's grid, a text
as Writer's pages, presentations and drawings as Impress and Draw show them) while LibreOffice
loads underneath. Once it has loaded, LibreOffice takes its place and **edit** is instant.

The first time, the browser fetches LibreOffice (about 40 MB compressed) and keeps it. The
[desktop app](/desktop/) opens office files in the default browser, which keeps them the same way.

## Saving

The office **saves by itself** after a pause in your work, into the file itself. What others save
meanwhile is taken in, merged:

- spreadsheets by sheet, row and cell;
- documents by paragraph and table;
- presentations and drawings by slide and shape.

## Together

- The toolbar shows **who else has the file open**: a number, and the names on hover.
- In a **spreadsheet**, cells typed by others show in your copy within half a second. When two people
  change one cell at once, both are told, in red, in the status bar.
- **share** in the toolbar opens the share window for the file.

## Macros

Basic and VBA macros (in xlsm, docm and OpenDocument files) run **only when you say so**. osada's
build of LibreOffice includes the Basic engine and VBA support.

## Read only

A file you may only read, or one that someone has locked in a program, opens read only.

## Where it comes from

The office is a site of the instance, marked `office` (admin → web). If your instance has none,
documents open in osada's quick editors.
