"""Round 54: osada's icon on every page: the portal links /favicon.svg, /favicon.ico and
/favicon.svg answer the SVG (/favicon.ico was a 404), the files' pages keep theirs.
    tests/dropin-ui.sh target/release/osada favicon.py"""
import sys
import urllib.request

base = sys.argv[1]
bad = 0


def get(p):
    with urllib.request.urlopen(base + p, timeout=10) as f:
        return f.status, f.headers.get("content-type", ""), f.read().decode(errors="replace")


for p in ("/favicon.ico", "/favicon.svg"):
    s, ct, b = get(p)
    ok = s == 200 and ct.startswith("image/svg+xml") and b.startswith("<svg")
    print(("ok   " if ok else "FAIL ") + f"{p}: {s} {ct}")
    bad += not ok
for p in ("/", "/signin", "/files/home/"):
    b = get(p)[2]
    ok = 'rel="icon"' in b
    print(("ok   " if ok else "FAIL ") + f"{p} links an icon")
    bad += not ok
print("all ok" if not bad else f"{bad} failed")
sys.exit(1 if bad else 0)
