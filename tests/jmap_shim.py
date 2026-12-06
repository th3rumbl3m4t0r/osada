"""Test-only (tests/calendar.sh): passes requests on to Stalwart; a Bearer token osada signed for a
person is swapped for Basic <its email claim>:<the test accounts' password> (no signature checked:
it listens in the test's network namespace only). Stalwart trusting osada's tokens itself is
production's (Round 15); this keeps the test free of an OIDC directory.

    python3 -I tests/jmap_shim.py <port> <Stalwart's URL> <file with the accounts' password>
"""
import base64
import http.server
import json
import sys
import urllib.error
import urllib.request

PORT, UP, PWF = int(sys.argv[1]), sys.argv[2].rstrip('/'), sys.argv[3]


class H(http.server.BaseHTTPRequestHandler):
    def go(self):
        n = int(self.headers.get('content-length') or 0)
        body = self.rfile.read(n) if n else None
        hdr = {k: v for k, v in self.headers.items() if k.lower() not in ('host', 'content-length', 'connection', 'accept-encoding', 'authorization')}
        a = self.headers.get('authorization', '')
        if a.startswith('Bearer '):
            seg = a[7:].split('.')[1]
            claims = json.loads(base64.urlsafe_b64decode(seg + '=' * (-len(seg) % 4)))
            pw = open(PWF).read().strip()
            hdr['Authorization'] = 'Basic ' + base64.b64encode(f"{claims['email']}:{pw}".encode()).decode()
        elif a:
            hdr['Authorization'] = a
        req = urllib.request.Request(UP + self.path, data=body, headers=hdr, method=self.command)
        try:
            r = urllib.request.urlopen(req, timeout=30)
            code, data, ct = r.status, r.read(), r.headers.get('content-type', '')
        except urllib.error.HTTPError as e:
            code, data, ct = e.code, e.read(), e.headers.get('content-type', '')
        self.send_response(code)
        self.send_header('content-type', ct or 'application/json')
        self.send_header('content-length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = go

    def log_message(self, *a):
        pass


http.server.ThreadingHTTPServer(('127.0.0.1', PORT), H).serve_forever()
