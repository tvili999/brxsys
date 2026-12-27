"""Tests the pace of the skill's `web` script without a browser: a fake page, and a clock that only
its waits move. `cargo test` runs it (`web_keeps_a_persons_pace`)."""
import contextlib, importlib.machinery, importlib.util, io, os, tempfile, types, unittest
from unittest import mock

PATH = os.path.join(os.path.dirname(__file__), "../src/skills/computer-use/scripts/web")
loader = importlib.machinery.SourceFileLoader("web", PATH)
web = importlib.util.module_from_spec(importlib.util.spec_from_loader("web", loader))
loader.exec_module(web)


class Page:
    """A page on which every element leads to `to` (None: it loads nothing)."""

    def __init__(self, url, clock, to=()):
        self.url, self.clock, self.to, self.waited = url, clock, to, 0
        self.frames = [self]
        self.first = self

    def locator(self, _):
        return self

    def count(self):
        return 1

    def evaluate(self, *_, **__):
        return None if self.to is None else list(self.to)

    def wait_for_timeout(self, ms):
        self.waited += ms / 1000
        self.clock[0] += ms / 1000


class Pace(unittest.TestCase):
    def setUp(self):
        dir = tempfile.TemporaryDirectory()
        self.addCleanup(dir.cleanup)
        self.clock = [1_000_000.0]
        for patch in (mock.patch.object(web, "LOADS", dir.name + "/cache/loads.json"),
                      mock.patch.object(web.time, "time", lambda: self.clock[0]),
                      mock.patch.object(web.signal, "alarm")):
            patch.start()
            self.addCleanup(patch.stop)

    def wait(self, url, *step, to=()):
        page = Page(url, self.clock, to)
        web.pace(None, page, list(step))
        return page.waited

    def between(self, waited, limits):
        self.assertGreaterEqual(waited, limits[0])
        self.assertLessEqual(waited, limits[1] + 0.01)

    def test_sites(self):
        for url in ("http://localhost:8080/", "http://app.localhost/", "http://127.0.0.1/", "http://10.0.0.5:3000/",
                    "http://169.254.1.1/", "http://[::1]/",
                    "about:blank", "file:///tmp/a.html", "data:text/html,hi", "chrome://version", "http://[bad"):
            self.assertIsNone(web.site(url), url)
        for url in ("https://example.com/a", "https://www.Example.com:8443/", "https://a.b.example.com./",
                    "view-source:https://example.com/", "https://localhost@example.com/"):
            self.assertEqual(web.site(url), "example.com", url)
        self.assertEqual(web.site("http://8.8.8.8/"), "8.8.8.8")
        self.assertEqual(web.site("http://localhost.example.com/"), "example.com")

    def test_acting_pauses_and_reading_does_not(self):
        for step in (["click", "e1"], ["fill", "e1", "x"], ["select", "e1", "x"], ["press", "a"], ["press", "Enter"]):
            self.between(self.wait("https://example.com/", *step), web.PAUSE)
            self.assertEqual(self.wait("http://localhost/", *step), 0)
        web.loaded("https://example.com/")
        for step in (["snap"], ["text"], ["shot"], ["tabs"], ["js", "document.title"], ["js", "location.href"]):
            self.assertEqual(self.wait("https://example.com/", *step), 0)

    def test_loads_on_a_site_are_apart(self):
        self.assertEqual(self.wait("about:blank", "open", "example.com"), 0)
        self.between(self.wait("about:blank", "open", "www.example.com/b"), web.LOAD_GAP)
        # Another site doesn't wait for it, nor does a local one.
        self.assertEqual(self.wait("about:blank", "open", "example.org"), 0)
        self.assertEqual(self.wait("about:blank", "open", "localhost:3000"), 0)
        self.assertEqual(self.wait("about:blank", "open", "localhost:3000"), 0)
        self.clock[0] += web.LOAD_GAP[1]
        self.assertEqual(self.wait("about:blank", "new", "example.com"), 0)

    def test_steps_that_may_load_a_page_keep_the_gap(self):
        site = "https://example.com/"
        for step in (["click", "e1"], ["select", "e1", "x"], ["press", "Enter"], ["press", "Control+r"],
                     ["press", "Space", "e1"], ["js", "location.reload()"], ["js", "location.href = '/b'"]):
            web.loaded(site)
            self.between(self.wait(site, *step), web.LOAD_GAP)
        # A link from a local page to a site, and a click that loads nothing.
        web.loaded(site)
        self.between(self.wait("http://localhost/", "click", "e1", to=[site]), web.LOAD_GAP)
        web.loaded(site)
        self.between(self.wait(site, "click", "e1", to=None), web.PAUSE)

    def test_waits_again_when_another_call_loaded_a_page(self):
        web.loaded("https://example.com/")
        page = Page("about:blank", self.clock)
        wait = page.wait_for_timeout

        waits = []

        def busy(ms):
            wait(ms)
            waits.append(ms / 1000)
            if len(waits) == 1:
                web.loaded("https://example.com/")
        page.wait_for_timeout = busy
        web.pace(None, page, ["open", "example.com"])
        self.assertEqual(len(waits), 2)
        for waited in waits:
            self.between(waited, web.LOAD_GAP)

    def test_a_broken_or_future_file_does_not_block(self):
        web.loaded("https://example.com/")
        self.clock[0] -= 5000
        self.assertEqual(self.wait("about:blank", "open", "example.com"), 0)
        for text in ("", "[]", '{"example.com": null}'):
            with open(web.LOADS, "w") as f:
                f.write(text)
            self.assertEqual(self.wait("about:blank", "open", "example.com"), 0)

    def test_a_pause_does_not_count_for_the_step(self):
        web.STEP[2] = self.clock[0]
        web.loaded("https://example.com/")
        self.assertGreater(self.wait("about:blank", "open", "example.com"), 0)
        self.assertEqual(web.STEP[2], self.clock[0])

    def refused(self, status, headers=()):
        web.ANSWERS.append(types.SimpleNamespace(status=status, url="https://example.com/", headers=dict(headers)))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            try:
                web.refused()
                stopped = False
            except SystemExit:
                stopped = True
        return stopped, out.getvalue()

    def test_errors_are_printed_and_429_stops(self):
        self.assertEqual(self.refused(200), (False, ""))
        self.assertEqual(self.refused(404), (False, "HTTP 404 https://example.com/\n"))
        stopped, out = self.refused(429, {"retry-after": "120"})
        self.assertTrue(stopped)
        self.assertIn("HTTP 429 https://example.com/\nRetry-After: 120 s\n", out)
        self.assertIn("stop using it now", out)
        self.assertNotIn("Retry-After", self.refused(429)[1])


if __name__ == "__main__":
    unittest.main()
