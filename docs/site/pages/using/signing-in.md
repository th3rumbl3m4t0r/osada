# Signing in and your account

## Signing in

Open your osada's address and sign in with your name and password. If your account has a second
step, osada then asks for it:

- a code from an **authenticator app** (TOTP), or
- a **security key** or **passkey**.

After three wrong codes osada takes no more until the app shows the next one (up to 30 seconds),
however many times the password is given again.

Some accounts must use a security key: the administrators of the whole organisation, for example,
when the organisation's rules say so. Their first key is registered at their first sign-in.

Your name also works as your **UPN**, `name@<the instance's domain>`, which is how people of other
osada instances find you.

::: note Where you may sign in from
Your administrator may limit your account to some networks outside home (by address block or by
provider). If osada says your account cannot be used from where you are, ask them. After several
failed sign-ins from one address, that address is banned for a while.
:::

## Your account

Your name at the top right opens **your account**:

- **password**: change it;
- **authenticator app**: set up TOTP (scan the code, type one to confirm);
- **security keys**: add a security key or a passkey (ES256 or EdDSA), name them, remove them;
- **where you are signed in**: every session with when it started, when it ends and from where;
  sign out the others;
- **mail programs**: app passwords for IMAP, SMTP, CalDAV and CardDAV, one for each program, each
  removable on its own (when your instance has mail);
- **status and working hours** (with the calendar): see [the calendar](/using/calendar).

Security keys and passkeys work over https at a name, or at `http://localhost`: browsers allow them
nowhere else.

## Settings

**settings** (in the header) holds what belongs to the files part of osada:

| window | what |
|---|---|
| **account** | who you are signed in as, and changing your password |
| **editing documents** | where documents open: in the office (LibreOffice in the browser: everything it has, macros too; needs a big screen and 2 GB of memory) or in the quick editors (light, for phones and small changes) |
| **csv files** | the default width of columns |
| **external storage (sftp)** | SFTP servers of your own, shown as places in files |
| **phones** | pairing the Android app and the folders it copies home |
| **API keys** | keys for your own scripts ([the files API](/dev/api)) |
| **desktop app and WebDAV** | passwords for the desktop app and WebDAV programs, never your osada password |
| **about** | osada's version, and the address you reach it from |

## Language, night and day

The language picker is at the top right: English, Czech, Slovak, Hungarian, French and German.
Once you are signed in, your pick is kept with your account and follows you to other browsers.

Every page has a **night** (dark brown) and a **day** (cool grey) look, and one **accent** colour of
your choice: the controls are at the top right too. The choice is kept in the browser.

## Signing out

Your name → **sign out** ends this session. The account page signs out the others.
