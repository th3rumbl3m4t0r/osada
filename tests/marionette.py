"""Headless Firefox over Marionette (its own protocol: length-prefixed JSON on a TCP port), for
driving the test osada in Firefox as tests/cdp.py does in Chromium. Round 36: the office's page is
a file's page in Firefox (no Document-Isolation-Policy there)."""
import base64
import json
import os
import shutil
import socket
import subprocess
import tempfile
import time


class Firefox:
    def __init__(self, width=1400, height=900, port=28285):
        self.prof = tempfile.mkdtemp(prefix='ff-')
        with open(os.path.join(self.prof, 'user.js'), 'w') as f:
            for k, v in {'marionette.port': port, 'browser.shell.checkDefaultBrowser': False, 'browser.startup.homepage_override.mstone': 'ignore',
                         'datareporting.policy.dataSubmissionEnabled': False, 'toolkit.telemetry.reportingpolicy.firstRun': False,
                         'browser.tabs.warnOnClose': False, 'app.update.disabledForTesting': True, 'dom.disable_beforeunload': True,
                         # LibreOffice (Qt) draws with WebGL: in software where there is no GPU
                         'webgl.force-enabled': True, 'webgl.disable-fail-if-major-performance-caveat': True, 'gfx.webrender.software': True}.items():
                f.write(f'user_pref({json.dumps(k)}, {json.dumps(v)});\n')
        self.proc = subprocess.Popen(['firefox', '--headless', '--marionette', '--no-remote', '--profile', self.prof, '--width', str(width), '--height', str(height), 'about:blank'],
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                     # WebGL with no GPU: Mesa's software one, through EGL
                                     env={**os.environ, 'LIBGL_ALWAYS_SOFTWARE': '1', 'MOZ_WEBGL_FORCE_EGL': '1'})
        end = time.time() + 60
        while True:
            try:
                self.s = socket.create_connection(('127.0.0.1', port), timeout=5)
                break
            except OSError:
                if time.time() > end:
                    raise
                time.sleep(0.5)
        self.s.settimeout(600)
        self.buf = b''
        self.n = 0
        self._recv()   # its hello
        self.cmd('WebDriver:NewSession', capabilities={'alwaysMatch': {'pageLoadStrategy': 'eager'}})
        self.cmd('WebDriver:SetWindowRect', width=width, height=height)

    def _recv(self):
        while b':' not in self.buf:
            self.buf += self.s.recv(1 << 16)
        n, rest = self.buf.split(b':', 1)
        n = int(n)
        while len(rest) < n:
            c = self.s.recv(1 << 20)
            if not c:
                raise RuntimeError('firefox closed the connection')
            rest += c
        self.buf = rest[n:]
        return json.loads(rest[:n])

    def cmd(self, name, **params):
        self.n += 1
        m = json.dumps([0, self.n, name, params]).encode()
        self.s.sendall(str(len(m)).encode() + b':' + m)
        while True:
            r = self._recv()
            if isinstance(r, list) and r[0] == 1 and r[1] == self.n:
                if r[2]:
                    raise RuntimeError(f'{name}: {r[2].get("error")}: {r[2].get("message", "")[:300]}')
                return r[3]

    def js(self, expr):
        """an expression's value (a promise's, awaited)"""
        r = self.cmd('WebDriver:ExecuteScript', script=f'return (async () => ({expr}))();', args=[], scriptTimeout=600000)
        return r.get('value') if isinstance(r, dict) else r

    def wait(self, expr, secs=10):
        end = time.time() + secs
        while time.time() < end:
            try:
                v = self.js(expr)
                if v:
                    return v
            except RuntimeError:
                pass
            time.sleep(0.2)
        return False

    def go(self, url):
        self.cmd('WebDriver:Navigate', url=url)

    def screenshot_b64(self):
        r = self.cmd('WebDriver:TakeScreenshot', full=False)
        return r.get('value') if isinstance(r, dict) else r

    def screenshot(self, path):
        open(path, 'wb').write(base64.b64decode(self.screenshot_b64()))

    def close(self):
        try:
            self.cmd('Marionette:Quit')
        except Exception:
            pass
        try:
            self.proc.wait(10)
        except Exception:
            self.proc.kill()
        shutil.rmtree(self.prof, ignore_errors=True)
