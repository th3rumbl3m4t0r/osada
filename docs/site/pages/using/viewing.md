# Looking at files

![A spreadsheet in the viewer](/img/view.png)

**open** shows a file in the browser, without downloading it. osada reads these kinds itself:

| kind | formats |
|---|---|
| video and music | what the browser plays, with seeking |
| pictures | the usual ones, and TIFF, Photoshop and camera raw |
| PDF | page by page (pdf.js) |
| text | plain text, code, Markdown (rendered) |
| spreadsheets | ods, xlsx, xls, csv |
| documents | odt, docx, doc, rtf |
| presentations | odp, pptx, ppt |
| mail | eml, msg |
| archives | zip, 7z, rar, tar and more; the files inside open too |
| other | e-books (epub), calendars, contacts, fonts |

The left and right arrows go to the previous and next picture or video in the folder; Esc closes.

A file you are looking at follows its changes: when someone saves it (in the editor, a program, or
a sync), the view shows the new version within about five seconds, where you were in it. Videos
and music are not reloaded while they play, and a document in the office follows its edits by
itself.

## Documents in the office

A document, a spreadsheet or a presentation opens as the **office** would show it: osada draws it at
once (Calc's grid, Writer's pages, Impress's slides) while LibreOffice loads underneath. When it
is ready, LibreOffice takes its place, and **edit** is instant from then on. With the quick editors
chosen in settings, documents open in osada's own view instead. See [the office](/using/office).

## Who else has it open

The file's page says when someone else has the file open: in the office (a number, the names on
hover), or in a program on their computer (a 🔒 with who and where).
