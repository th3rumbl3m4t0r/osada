# The look and themes

How osada looks is yours to choose. Every person has their own look, kept with their account, so it
follows them to every browser and computer. Beyond the two looks osada comes with, anyone can write
a **theme** of their own and share it with everyone on the instance.

## Choosing a look

**settings → look** shows a card for each look you may use:

- **x11**: osada's own look and the default. The menus run in a line at the top, the text is
  monospaced, corners are sharp and nothing moves.
- **modern**: a menu down the left side with an icon for every entry (files, search, shared,
  links, wiki, chat, calendar, contacts, admin, your account, settings, log out). The text is a
  plain sans-serif, the corners are soft, and things ease in and out.
- your own **themes**, and the themes others have **shared with everyone** here, each named with
  who made it and which look it builds on.

Click a card and the look changes at once, on every page: the files and the search as well as the
start page, chat, the calendar, the admin pages and the webmail (maildot follows modern and the
themes built on it; a theme's sheet applies there too).

Under the cards:

- **night / day**: *night*, *day* or **as the device**, which follows the light or dark setting of
  your computer or phone and changes when it does. The night / day button in the menu (modern) or
  in the header (x11) switches too.
- **accent**: the one colour osada uses for marks, links and the current page.

## The modern look's menu

- **The arrow at the top** narrows the menu to its icons and widens it again. osada remembers which
  you chose, with your account. Point at an icon to see its name.
- **admin** opens in place, with an arrow of its own, to show its tabs (nodes, IdP, files, mail,
  web, users, logs, query and so on, whichever your role gives you). On the admin pages it opens by
  itself and marks the tab you are on. While the menu is narrow, pointing at admin shows its tabs
  beside the menu. The menu picks the tabs up the first time you open the admin pages.
- At the bottom: your account, settings, log out, the language, night or day, and the accent.
- **On a phone** the menu waits behind the ☰ button at the top left, slides in from the left, and
  closes again when you pick an entry or tap beside it.
- If you prefer less motion (the *reduce motion* setting of your system), the modern look does not
  animate.

## Making a theme

A theme is a **style sheet** (CSS) laid over one of the two looks, its **base**. You only write
what should differ: colours, shapes, sizes, fonts, icons.

1. **settings → look → new theme**.
2. Give it a **name** and choose the look it goes **over** (modern or x11).
3. Write the **style sheet**. It starts from a template that lists the usual variables, so changing
   a colour is often all it takes. With **show it on this page while writing** ticked, the page
   behind the editor shows the theme as you type.
4. **make it**. The theme is now among your looks; click its card to use it.

**edit** on its line changes it later; people using it get the new version with their next page.
**remove** deletes it, and whoever used it goes back to x11.

### Sharing a theme

Tick **share with everyone here** and every account of this instance sees the theme among their
looks, can use it, or can take a **copy** of their own to change. Only you can change or remove it
(an administrator can also remove a shared theme). If you stop sharing it, the people who used it
go back to x11. Themes are never shared with other instances.

## Writing the style sheet

### Where to start a rule

Start every rule with the look it is for, `html.skin-modern` or `html.skin-x11`. The theme is
loaded after osada's own sheets, so a rule that is just as specific wins:

```css
/* night */
html.skin-modern.theme-night {
  --bg: #10141a;
  --panel: #171c23;
  --fg: #e8ebf0;
}
/* day */
html.skin-modern.theme-day {
  --bg: #f4f5f7;
  --panel: #ffffff;
  --fg: #1b2028;
}
```

### The variables

Both looks are built on the same variables. Set them for `.theme-night` and `.theme-day`
separately, or for both at once.

| variable | what it colours |
|---|---|
| `--bg` | the page behind everything |
| `--panel` | windows, the menu, the status line |
| `--panel-2` | fields and buttons, a list's row under the pointer (x11) |
| `--fg` | text |
| `--fg-dim` | quieter text: labels, dates, sizes |
| `--border` | lines and frames |
| `--titlebar` | window titles and the status line (x11) |
| `--accent` | the accent: marks, links, the current entry; each person sets their own |
| `--accent-soft` | a light tint of the accent (marked search words, the current menu entry) |
| `--ok`, `--warn`, `--danger` | good news, warnings, errors and the remove buttons |
| `--font-mono` | the monospaced font (all of x11; code and text files in modern) |

The modern look adds:

| variable | what it sets |
|---|---|
| `--font-ui` | the font of the pages |
| `--sb-bg` | the menu's background |
| `--hover` | what is under the pointer |
| `--radius`, `--radius-s` | the corners of windows; of buttons, fields and menu entries |
| `--sb-w`, `--sb-nw` | the menu's width, open and narrowed (248px and 68px) |
| `--sb-item` | the height of a menu entry (38px) |
| `--shadow`, `--shadow-pop` | the shadows of windows; of dialogs and menus |
| `--ease` | the curve every motion follows |

The accent belongs to each person. A theme that needs a fixed accent can still set it:
`html.skin-modern { --accent: #2f7fe0 !important; }`.

### What a theme can find on the page

- `html.skin-modern` or `html.skin-x11`: the look; `html.theme-night` or `html.theme-day`.
- `html.sb-narrow`: the modern menu is narrowed to its icons; `html.sb-open`: open on a phone;
  `html.sb-empty`: nobody is signed in (the sign-in page).
- `#topbar`: the header, which is the menu at the left in the modern look. Inside it are `#nav`
  (osada and the parts), `#who` (your account, settings, log out), the language picker
  (`.lang-pick`), the night / day button (`.sb-mode`) and the accent (`[data-x11-controls]`).
- `.sb-toggle`: the arrow at the top; `.sb-fold` and `.sb-sub`: admin's arrow and its tabs.
- `#app`: the page itself; `.statusbar`: the line under it.
- `.win` and `.titlebar`: windows and their titles; `.toolbar`; `table.x11`: tables;
  `button.primary`, `button.danger`; `.tag`: small labels such as a file's classification;
  `.tabs`: the rows of tabs on the start page and the admin pages.

### Icons

Every entry of the modern menu carries `data-ic="<name>"`, and its icon is the CSS variable
`--ic`, drawn in the entry's colour (as a mask). The names: `home`, `files`, `search`, `shared`,
`links`, `wiki`, `pictures`, `chat`, `calendar`, `contacts`, `mail`, `admin`, `settings`,
`account`, `logout`, `app` (other apps), `ext` (another site), `night`, `day`. To give one an
icon of your own, write it as an SVG `data:` URL (24×24, its shapes filled or stroked in any
single colour):

```css
html.skin-modern [data-ic="files"] {
  --ic: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='black' stroke-width='2'%3E%3Crect x='4' y='6' width='16' height='13' rx='2'/%3E%3C/svg%3E");
}
```

### Examples

A warmer night with rounder corners:

```css
html.skin-modern.theme-night {
  --bg: #17120f; --panel: #211a15; --panel-2: #2a221c; --sb-bg: #1b1511;
  --fg: #f1e7dc; --fg-dim: #a8998a; --border: #3a2f26;
}
html.skin-modern { --radius: 18px; --radius-s: 12px; }
```

The x11 look in high contrast:

```css
html.skin-x11.theme-night {
  --bg: #000; --panel: #000; --panel-2: #111; --titlebar: #000;
  --fg: #fff; --fg-dim: #ccc; --border: #fff;
}
```

A wider modern menu with bigger entries:

```css
html.skin-modern { --sb-w: 290px; --sb-item: 44px; }
html.skin-modern #topbar #nav > a { font-size: 15px; }
```

### What a theme may not do

A theme stays inside the page. It can change how things look, but it cannot fetch anything or run
anything:

- no `@import`;
- `url()` only with `data:`, so pictures and fonts are written into the sheet itself and nothing
  is loaded from elsewhere (an `@font-face` too: `src: url(data:font/woff2;base64,…)`);
- no `\` escapes written as hexadecimal numbers (`\2192`); write the character itself (`→`);
- at most 256 KiB, and at most 50 themes per person.

osada refuses a sheet that breaks these rules and says why. A theme is served from the instance as
a style sheet of its own, and pages accept no scripts from it.

## For administrators

Themes live in osada's database (the `themes` table) and go into its backups like everything else
in it. Which look a person uses is one of their settings (`skin`, `skin_mode`, `sidebar`). The
themes of a disabled or removed account are no longer offered to others, and the people who used
one of them see x11 again.
