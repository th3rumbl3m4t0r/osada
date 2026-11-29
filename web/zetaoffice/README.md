# office: LibreOffice in the browser, osada's editor for office files (Rounds 18, 28)

A site of osada's web module at `/web/zetaoffice/` on osada's own names, marked as the office
suite. Since Round 28 it is osada's editor for documents, spreadsheets, presentations, drawings
and rtf: "edit" in files opens them here (`?loc=…&path=…`; the quick editors stay a setting:
settings → editing documents). It works as osada's own editors do:

- it saves by itself: a moment (1.5 s) after typing stops, at the latest 20 s after the first
  change, in the format the file came in (PUT with If-Match and the edit session's id);
- what someone else saves comes in by itself, in place: by sheet, row and cell; by paragraph and
  table; by slide and shape. Theirs where only they changed something, mine where only I did; one
  undo step ("changes from elsewhere"). Saving on top of a change made meanwhile (412) merges
  first. Where a merge cannot be made, mine is kept next to the file ("<name> (mine …)") and
  theirs is shown;
- LibreOffice's own Save, Save As, Export (PDF), Print, Close and Reload go through the page
  (osada's dialogs: a copy in another format next to the file or downloaded, a PDF, print from a
  PDF, share);
- the edit sessions of Round 27 (open, alive, close): who edits, in the files log.

Files:

- `soffice.js`, `soffice.wasm`, `soffice.data`, `soffice.data.js.metadata`: LibreOffice compiled
  to WebAssembly. Either ZetaOffice (allotropia, https://cdn.zetaoffice.net/zetaoffice_latest/:
  no Basic, no VBA) or osada's own build with Basic, VBA, user forms and the Basic IDE
  (`deploy/office-engine/`). LibreOffice is MPL-2.0 (source: https://git.libreoffice.org/core).
  `.br` and `.gz` copies are sent to browsers that take them (about 52 MB with brotli for
  ZetaOffice; kept by the browser after).
- `zeta.js`: zetajs (MIT, https://github.com/allotropia/zetajs, `zetajs-LICENSE`).
- `index.html`, `office.js` (the page: saving, taking changes in, dialogs), `office_thread.js`
  (in LibreOffice's thread: open, pack, merge, LibreOffice's commands sent to the page),
  `office_merge.js` (the three-way merge of a document's model): osada's, the page derived from
  zetajs's `examples/web-office` (MIT).

The site needs these headers (its settings in admin → web): `Cross-Origin-Opener-Policy:
same-origin`, `Cross-Origin-Embedder-Policy: require-corp` (threads: SharedArrayBuffer).
A tab uses 1-2 GB of memory. LibreOffice draws with WebGL: a browser without it (a GPU on its
block list and no software fallback) cannot run the office.
Made by `deploy/zetaoffice-site.sh <folder> [owner]`. Tested by `tests/office28.sh`.
