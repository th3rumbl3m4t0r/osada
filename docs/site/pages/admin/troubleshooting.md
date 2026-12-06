# When something does not work

## The join waits

On the first node, `journalctl -u osada` says `dialing edge at …`: the new node's UDP port (7441, or
7442) cannot be reached from the first node. Check the provider's firewall. A token is good for an
hour; make a new one with the same `--at`.

## No certificate

DNS must point the names at the edges (all of them, if several). `journalctl -u osada-node` on the
issuer has Let's Encrypt's reason; `systemctl restart osada-node` there tries again at once. Admin →
dns shows which records are missing.

## Locked out

`osada rescue <name> --admin` on the first node prints a new password (see
[the command line](/admin/command-line)).

## Someone cannot sign in from outside

Their account's **outside networks** (admin → users) do not include where they are, or their address
was **banned** after failed sign-ins (admin → logs → bans: unban). A query shows what happened:

```
dataset = auth | filter user = "anna" | sort _time desc | limit 20
```

## The page says home cannot be reached

The edge answers but the first node does not: its line, its power, or the link. The edge keeps trying;
people can read what their browser kept ([when osada is away](/using/offline)). Admin → nodes, on an
edge, shows why a node does not answer.

## A file is locked

A 🔒 says who has it open and where (the desktop app, a WebDAV program). The lock ends when the
program closes the file, or after 10 minutes without a refresh.

## A shared file cannot be opened

Its classification may forbid the way it is reached: a public link to an *internal* file, a share
with everyone of a *restricted* one, a share with another instance of a *confidential* one. The owner
sees it in the share window.

## PDFs are not found by their text

Since 0.3.25 osada reads PDFs itself, and after the upgrade it reads every file again once. A PDF
that is still found only by its name has no text osada can read: a scan, or a PDF whose text is
drawn as pictures. Installing `pdftotext` (`dnf install poppler-utils` or `apt-get install
poppler-utils`) helps with some of these PDFs; others need their text recognised (OCR) first. On a
node confined by SELinux, osada needs to start itself (`can_exec`) for this, which the module from
0.3.25 on allows.

## SELinux

osada's services run unconfined (`unconfined_service_t`). If something is denied anyway:
`ausearch -m avc -ts recent`.

## Where to look

`journalctl -u osada` (the first node), `-u osada-node` (other nodes), `-u osada-web-agent` (containers,
disks), `-u stalwart` (mail), and admin → query for everything the cluster logged.
