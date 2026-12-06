# Classification

Any file or folder can carry one of three levels. Each level keeps the rules of the ones below it
and adds its own:

| level | who may have it |
|---|---|
| **for internal use** | anyone it is shared with, but **no public links** (nor links mailed to an address) |
| **restricted** | **named people only**, here or on other instances: no *everyone*, no links |
| **confidential** | **named people of this instance only**: it never leaves the instance |

A file with no level is shared as before.

## Setting a level

Select a file or folder in files and press **classify** (also in the right-click menu of the
desktop app as *classify…*). The window shows:

- the file's own level, and the level it gets from a folder above it, if any;
- what the new level would stop: links, the share with everyone, shares with other instances.

Choose the level and confirm. What the new level does not allow stops **at once**: the window says
how many links and shares it stopped.

## Who may change it

- Anyone who **may edit** the file may **raise** its level.
- Only the **owner** of the file, or an **administrator**, may **lower** it. In a group folder, the
  member who set the level, or an administrator, lowers it.

## Folders pass it on

A folder's level applies to **everything in it**, at any depth, and to what is put there later.
A file in a *confidential* folder is confidential, whatever it says itself. A file inside can have
a higher level of its own, never a lower one: the level that counts is the highest of the file's own
and of its folders'.

Moving a file or folder takes its own level with it; it then also gets the level of its new
folder. A **copy** does not keep the original's own level (only its new folder's, if any).

## Where it is checked

Not only when a share or link is made: **every time** the file is reached. A share or a link made
before the file was classified (or before its folder was) simply stops working, and works again if
the level is lowered. Lists (files, shared, search, a folder seen through a link) leave out what
may not be seen that way.

## What you see

- a small tag on the file's row and in the title of a classified folder: **internal**,
  **restricted**, **confidential**;
- the share window starts with the level and what it allows, and disables what it does not;
- the [search](/using/search) filters by classification.

## The logs

Every open of a **restricted** or **confidential** file is logged, even when the instance logs
only basic events, and the files log has a **class** column, so administrators see where such files
were opened from. See [logs](/admin/logs).
