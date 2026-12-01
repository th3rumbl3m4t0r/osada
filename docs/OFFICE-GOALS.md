# The office against the owner's goals (Round 30 workshop, 2026-11-30)

The goals:

- **G1** A read-only open as fast as osada's light editors (under a second).
- **G2** Live viewing: where other people are in the document, and the same person's other tabs
  and sessions, with their changes appearing as they make them.
- **G3** Seamless editing in the desktop app and in the browser. Saving happens in the
  background, and so does resolving conflicts.
- **G4** When two edits collide (a conflict, or another person or session changing the same
  field), the field shows in red.

What osada has to build on:

- **The light editors of osada 0.1**, about 8,000 lines, open in well under a second:
  - text: rich.js, the document editor, with odt edited and docx, doc and rtf read in;
  - spreadsheets: sheet.js and xlsx.js, with number formats, formulas and calculation (ods
    edited, xlsx shown);
  - presentations: slides.js, with odp edited and pptx/ppt read in.
- **The office**: LibreOffice in the browser, which also runs in the desktop app.
  - It saves by itself and does a three-way merge by cell, row, paragraph, table, slide and shape.
  - It already counts the clashes (both sides changed the same place).
- **Who has a file open**: edit sessions with a count per window, refreshed every 15 s.

## Common to every path: a live session per open document in osada

- One small service in osada: a WebSocket per open document.
- It carries:
  - presence: who, which tab, and where (a cell like Sheet1!B5, a paragraph, a slide and shape,
    in words that any editor understands);
  - "saved" notices, at once instead of polling every 5 s;
  - the edits themselves as operations, where the editor can produce them.
- About 1–2 weeks.
- It gives G2's presence and "where" to every editor, and makes the light viewers live: a view
  refreshes within a second of each save.
- B and C bring their own session for the editing itself; osada's is still needed for the light
  viewers and the file list.

## The options against the goals

Effort is for one developer with AI help. "Weeks" are working weeks.

| | G1 fast read-only | G2 live presence and changes | G3 desktop + browser, background save and merge | G4 red on collisions |
|---|---|---|---|---|
| **A** LibreOffice in the browser only | not alone (6–8 s); yes with the light viewer in front | presence yes; others' places drawn over LibreOffice's window for sheets, roughly for text; changes live per cell for sheets, only per save for text | yes (it is what we have), but each save stands it still 0.2 s on big sheets | sheets: yes (overlay); text: a mark in the margin, roughly |
| **B** Collabora Online + osada WOPI | 1–2 s; under 1 s with the light viewer in front | yes, built in: everyone's cursor and selection, every tab as its own view, changes per keystroke | browser and desktop online: one live document, saved in the background, no conflicts between them. Offline desktop edits: merged on return, the hard part | needs our own build of Collabora's browser client (open source) |
| **C** OnlyOffice | 2–3 s; under 1 s with the light viewer in front | yes, built in (fast or strict co-editing) | online only; ODF files converted; macros do not run | its strict mode locks what others edit (no collisions); red needs changes deep in its editors |
| **D** osada's light editors, grown | yes, already | yes, designed in (a CRDT such as Yjs: presence, cursors, per keystroke) | yes, designed in: offline edits merge by themselves | yes, designed in: two values for one field at once is exactly what a CRDT reports |
| **E** D's editors for everyday files + LibreOffice (A or B) for the rest, one session for both | yes | yes in the light editors; in LibreOffice as in A or B | yes | yes in the light editors; as in A or B in LibreOffice |

### A. LibreOffice in the browser only, about 3–4 months for sheets (text weaker)

- G1:
  - the light viewer shows the file at once, and LibreOffice starts behind it (1–2 weeks);
  - the catch: the light viewer and LibreOffice do not lay things out identically, so the page
    jumps when editing starts.
- G2:
  - LibreOffice reports where the person is (the selection through UNO). The session passes it
    on, and the page draws the others' cursors over LibreOffice's window.
  - For sheets the cell rectangle can be computed (visible range, column widths, row heights,
    zoom): 2–3 weeks.
  - For text there is no way to ask LibreOffice where a paragraph is on screen except the own
    cursor's, so others are only marked roughly: 3–4 weeks.
  - Changes live: for sheets as cell operations, recorded through listeners and applied through
    UNO in the others' LibreOffice (3–5 weeks).
  - For text only paragraph replacements, which lose a little each time (6–10 weeks), so in
    practice text stays "per save" (every few seconds, merged).
- G3: what we have.
  - Removing the 0.2 s save freeze: the session applies the operations to a LibreOffice on the
    server that writes the file (sheets, 3–5 weeks).
  - Removing the 2 s merge freeze (1–2 weeks).
- G4:
  - the merge already knows the clashes, and the session knows who is in which cell;
  - red cells over LibreOffice's window: 1–2 weeks once G2's overlay exists;
  - text: a red mark beside the paragraph.
- Stays: 6–8 s before editing can start; 1–1.5 GB per tab; LibreOffice's interface on phones.

### B. Collabora Online, about 2–3 months, if typing feels native

- WOPI in osada:
  - the endpoints: CheckFileInfo, GetFile, PutFile, Lock, RefreshLock, Unlock and
    PutRelativeFile, with a per-user, per-file token;
  - Collabora runs as a container on home;
  - about 3 weeks with osada's look on its interface.
- G1: Collabora's own view takes 1–2 s; the light viewer in front makes it instant (1 week).
- G2:
  - built in. Every person and every tab is a view with a name and colour; cursors, selections
    and changes appear as they are typed.
  - osada's file list learns who is in from the session (1 week).
- G3:
  - in the browser and in the desktop app (its window opens Collabora's page), everyone edits one
    live document on the server;
  - Collabora saves it through WOPI by itself, and there are no conflicts between them;
  - offline, the desktop app keeps LibreOffice in the browser, as now. Bringing an offline edit
    back into a document others are editing live is the hard part:
    - Collabora can only reload the whole document;
    - our merge would have to run on the server and the result go in as edits (2–4 weeks, the
      least certain item).
- G4:
  - Collabora shows the others' cells and cursors in their own colours, not as conflicts;
  - red when someone else changes the field you are in, and red for what an offline merge could
    not reconcile: a change to its browser client, which is open source (MPL), so we would build
    our own (3–5 weeks, and kept up with each release).
- Risks:
  - every keystroke goes to home through edge1 and back. Measure it first (a 2-day trial);
  - its memory on home (300–500 MB, plus 50–150 MB per open document);
  - the free CODE build's limits and notices (our own build lifts them).

### C. OnlyOffice, about 2–3 months, the weakest fit

- Co-editing and cursors are built in. Strict mode locks the paragraph or cell someone is in and
  shows it to the others: "red" is close to its locking, but making it red and marking merge
  conflicts means changing its editors (a very large code base).
- Against it:
  - .odt and .ods are converted to Microsoft's formats inside (fidelity);
  - Basic and VBA macros do not run;
  - it does not work offline in the desktop app;
  - it is a heavy server (2–4 GB) under the AGPL, with about 20 connections in the free edition.

### D. osada's own editors, grown: the goals fully, the features not

- G1 is met already. G2, G3 and G4 come from putting the documents of the light editors into a
  CRDT (Yjs or Automerge), shared through the session:
  - presence and cursors (Yjs "awareness"): 2–3 weeks;
  - live editing per keystroke for sheets (cells, rows, sheets) and text (paragraphs, runs):
    6–10 weeks;
  - offline in the desktop app with an automatic merge on return: 2–3 weeks. The CRDT does the
    merging; osada keeps the document's state beside the file;
  - red on collisions: a field changed by two sessions at once keeps both values. Show it red and
    let the person pick: 2–3 weeks.
  - About 3–5 months for sheets and text with all four goals.
- The catch is the features and fidelity, as in the earlier note: pivot tables, charts, tracked
  changes, footnotes, macros and so on are years.
- The catch to watch first: **saving a file a light editor does not fully understand must not
  lose what it did not understand.** The writers must patch the original file (keep every part
  they did not touch) instead of writing it anew: 1–2 months per format family, and needed
  before anyone edits real Office files this way.

### E. The light editors for everyday files, LibreOffice for the rest, one session for both (recommended shape)

- Every document opens instantly in osada's own editor (G1) and is live there (G2, G4), from D's
  collaboration layer.
- When a file has something the light editor does not handle, or the person asks for the full
  office, it opens in LibreOffice: in the browser (A), or in Collabora (B) if the trial is good.
  - LibreOffice joins the same session: sheets per cell (as in A); text per save, merged, with
    clashes red.
- Desktop app: the same pages, offline as well; the CRDT and the merge bring the edits back.
- About 4–6 months to the four goals for sheets and text, light editors first. LibreOffice's side
  keeps improving after that.

## Recommendation

1. **The trial first (2 days):** run Collabora (CODE) in a container on home behind osada and
   measure typing through edge1 from where you work. It decides between B and A for the
   LibreOffice side.
2. **Start with the session service (1–2 weeks).** Every path needs it:
   - presence with places, and per-tab sessions;
   - instant "saved" notices instead of polling;
   - the light viewers updating live;
   - the office's existing merge reporting its clashes, shown red where the editor can.
3. **Then E with the light editors (3–5 months):**
   - a CRDT under sheet.js, rich.js and slides.js;
   - writers that keep what they do not understand;
   - red on collisions; offline in the desktop app.
   - Meanwhile LibreOffice (B if the trial is good, else A) handles complex files.

All four goals are achievable for spreadsheets and ordinary text documents. Complex documents in
LibreOffice get presence and background merging with red marks, but per-keystroke live editing
there only with B. The one thing not achievable at any reasonable cost is LibreOffice's full
feature set in our own editors.

## Hardness scores instead of time (owner, 2026-11-30)

The weeks above were conventional estimates. osada's own pace makes them misleading, so the owner
asked for a score against the work done on osada so far.

- **Points**: the amount of work. All of osada so far = 100: about 100,000 lines of its own code
  (Rust 55k, the 0.1 pages and editors 20k, admin pages 7k, tests 9k, packaging 4k) in about 280
  commits and 30 rounds, plus LibreOffice compiled to WebAssembly (its WASM bridge patched, Qt5 for
  wasm). 1 point is about 1,000 lines of average osada work. Work inside LibreOffice's or Collabora's
  own code counts triple: most of it is learning their code.
- **Grade 1–5**: how sure. 1 known ground; 3 foreign code to learn; 5 may hit a wall that cannot be
  engineered around.

Anchors from osada:

| part of osada so far | points | grade |
|---|---|---|
| osada 0.1 brought into 0.2 (IdP, wiki, pictures, backups, federation) | 16 | 2 |
| storage groups, placement, spreading | 5 | 3 |
| relay, links, directory | 4 | 3 |
| the light editors (text, spreadsheet, slides) | 5 | 3 |
| the office so far (LibreOffice to WASM, UNO from the page, saving by itself, three-way merge, macros, the freezes) | 10 | 5 |

The options, each to all four goals and including the session service (4 points, grade 2):

| option | points | grade | what it reaches; its hardest pieces |
|---|---|---|---|
| A LibreOffice in the browser | ~23 | 4 | all four for sheets; text live only per save. 6–8 s before editing and 1–1.5 GB per tab stay. Hardest: cells live between LibreOffices (5, grade 4) |
| B Collabora | ~29 | 3 | all four for every document, if typing through edge1 feels native (the trial). Hardest: offline desktop edits merged into a live document (6, grade 4); red in its browser client, our own build (6 + 3, grade 3) |
| C OnlyOffice | ~20 for the reachable part | 5 | not all four: offline in the desktop app and ODF fidelity are walls |
| D the light editors grown | ~50 | 3 | all four for sheets, text and slides, instant editing, offline. Hardest: writers that keep what they do not understand (18, grade 3–4) |
| E D + LibreOffice for complex files | ~51 with A, ~62 with B | 3 | everything D does, and complex files in LibreOffice |
| D grown to a usable full office | 150–250 | 4 | |
| D grown to LibreOffice's features | 800–1,200 | 5 | 8–12 times all of osada |

B is the cheapest route to all four goals for every document, if the trial passes. D/E costs about
twice as much and adds instant editing and true offline work. If the trial fails, E with A.

Collabora's weight on home (6 cores, 7.7 GB, 0.9 GB in use): CODE 26.04.6.2 is a 499 MB
download. A process holding a preloaded LibreOffice forks one process per open document, so they
share LibreOffice's memory. It draws on the server: each view gets image tiles, every keystroke
goes to home and the changed tiles come back. Estimates for the trial to confirm: 300–500 MB
idle, 50–150 MB per open document, a few MB per extra view, CPU only while people type or scroll.

## The owner's choice to weigh (2026-11-30): LibreOffice in the browser, a pre-rendered viewer, osada's theme, comments; the server stays light

The aim: thousands of users without big servers. So nothing heavy runs on the server: LibreOffice
stays in the browser (as now), and the server stores files, stores renditions and passes small
messages.

1. **The viewer, instant.** Each save made in the office also exports a rendition from the same
   LibreOffice in the browser that saved it. osada's build exports PDF already (Export as PDF, Print).
   - The rendition: the pages as a PDF for text and slides; the sheets as a grid; a picture of the
     first screen as the editor shows it; the comments as a small JSON.
   - It is stored beside the version. Opening a file shows it in under a second, phones included.
   - **One viewer per file type (owner).** The simple types stay homegrown: txt, md, csv/tsv, rtf.
     The office types go only to LibreOffice: docx, doc, odt, xlsx, xlsm, xls, ods, pptx, ppt, odp,
     odg. The rendition is LibreOffice's own output, so it is the same viewer, made earlier.
     osada's light readers for the office types (docx.js, xlsx.js, ods.js, odt.js, pptx.js, odp.js,
     msdoc.js, xls.js, msppt.js) retire.
   - Files that come without a rendition (uploads, the desktop app's sync, mail attachments): the
     browser that uploads them, or the desktop app, makes one in the background where it can.
     Otherwise the first person to open the file waits for LibreOffice once (6–8 s), and their
     browser leaves the rendition behind. No rendering on the server.
2. **The editor waits behind the viewer.** While someone reads, LibreOffice starts in the background
   (on devices that can carry it, so not phones), and Edit opens it where they were reading.
   - One LibreOffice stays alive per tab across documents.
   - The engine sits at an unchanging, hashed address, so the browser asks the server nothing about it.
   - Optional: a slimmer engine (fewer modules, its files loaded when needed) for a faster start.
3. **The theme.** The colours are done (Round 30). Next, osada's own toolbar and sidebar in HTML
   around LibreOffice's document canvas:
   - LibreOffice's menus and toolbars are hidden;
   - the buttons send LibreOffice's commands, and LibreOffice reports their state back (bold, the
     font, and so on);
   - its dialogs stay, in osada's colours.
   - **The homegrown editors look the same (owner).** The same toolbar, sidebar, comments margin and
     presence go around them as around LibreOffice. Inside, they use LibreOffice's look: its fonts
     (Liberation, Carlito, Caladea, from the engine), the same white page and margins for rtf and
     txt, and Calc's grid for csv (header colours, default column width and row height, 10 pt
     Liberation Sans). A csv and an xlsx, or an rtf and a docx, then differ only where the formats
     do.
4. **Comments.** They are kept in the document itself (Word's and LibreOffice's own comments), so
   they travel with the file to people outside osada: threads, replies, resolved.
   - The viewer shows them in a margin.
   - Comment, reply and resolve work from the viewer too, phones included. A comment shows for
     everyone at once through the session, and a LibreOffice writes it into the file in the
     background: the commenter's, or one that has the document open.
   - The merge learns comments: today it only carries them inside the blocks it copies.
   - Mentions become osada notifications.
5. **The live session.** Presence and places, "saved" notices, comments live, sheets live per cell,
   clashes red.

The server's cost per user: storage for files and renditions, and one WebSocket with small
messages. The engine (55 MB) downloads once per browser per engine version, served from edge1's
edge cache. Its version is kept apart from osada's releases so that a release does not make
everyone download it again: 1,000 users × 55 MB = 55 GB of traffic per engine update. Nothing is
computed per keystroke. Collabora would need about 100 MB of server memory per open document.

What it cannot do:

- editing needs a computer, not a phone (1–1.5 GB of memory per tab). Phones read and comment;
- text is live per save (every few seconds, merged, clashes red in the margin), not per keystroke.
  Sheets are live per cell;
- the first open on a new device downloads 55 MB.

Scores (all of osada so far = 100):

| piece | points | grade |
|---|---|---|
| live session: presence, places, saved notices, comments and cells carried live | 4 | 2 |
| pre-rendered viewer: renditions from the saving browser, the uploader's browser and the desktop app, the viewer, opening the editor at the same place; the light office readers retired | 7 | 2 |
| editor ready behind the viewer: started in the background, one per tab, unchanging engine addresses | 3 | 3 |
| osada's toolbar and sidebar around LibreOffice's canvas, icons; the homegrown editors (csv, rtf, txt, md) in the same frame and LibreOffice's look | 8 | 3 |
| comments: in the file, the viewer's margin, from the viewer and phones, merged, live, mentions | 11 | 3 |
| sheets live per cell, the others' places drawn, red clashes | 11 | 4 |
| the 2 s merge freeze made small; saving when the person pauses | 2 | 3 |
| **total** | **~46** | **3** |
| optional: a slimmer engine for a faster start | 4 | 4 |

About 15 points more than Collabora (whose comments are built in): the price of a server that
stays light.
Order: the session and the viewer first (11 points: the instant open), then comments, the
toolbar, live sheets and red.

## Later (the owner's list, 2026-11-30)

After the five pieces above (the slow first read-only open, then live cells and red clashes; the
slimmer engine optional):

- **An Android app (APK) that ships the engine**, so phones need not download it.
- **A desktop osada app** (owner, 2026-11-30). Round 28 made osada desktop 0.1.0 (Electron,
  `desktop/`, RPMs for Rocky Linux 9 and 10, built, not published): the osada server in a window and
  files on the computer in the bundled office. To grow into osada's desktop app: the same frame and
  editors as the browser, renditions made for files it syncs or opens, offline work merged on
  return, more systems than Rocky.
- **Mentions**: an inbox of them; mentions for the members of a group folder.
- **Renamed files** keep their comment queue and their views.
- **The files map** (Round 30, unfinished, kept out of releases).
- **Publishing** to repo.th3rumbl3.com and GitHub (both at 0.3.3; each time with the owner's
  approval).
