#!/usr/bin/env python3
"""Tests of scripts/work_lock.py (dasio#382) against a stand-in for dcontroller, which is another program on the network."""

import contextlib
import io
import json
import os
import pathlib
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import work_lock as wl  # noqa: E402

UNTIL = 1_900_000_000


class Dcontroller(ThreadingHTTPServer):
    """The locks' contract: docs/work-locks.md in zbynekdrlik/dcontroller."""

    daemon_threads = True

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.state = {"band-live": ("free", None), "master-live": ("free", None)}
        self.taken = []
        self.given = []
        self.error = None
        self.give_errors = 0
        self.url = f"http://127.0.0.1:{self.server_address[1]}"


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def answer(self, code, body):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        s = self.server
        if s.error:
            return self.answer(*s.error)
        self.answer(200, {"now": 1, "next_event": None, "locks": [{"id": i, "state": st, "holder": h, "leaving": None} for i, (st, h) in s.state.items()]})

    def do_POST(self):
        s = self.server
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/api/locks/give":
            if s.give_errors:
                s.give_errors -= 1
                return self.answer(503, b"starting")
            s.given.append(body["lease"])
            return self.answer(200, {"given": True})
        if s.error:
            return self.answer(*s.error)
        busy = [i for i in body["locks"] if s.state[i][0] != "free"]
        if busy:
            return self.answer(409, {"why": f"{busy[0]} is held by sound engineer", "lock": {}})
        s.taken.append(body)
        for i in body["locks"]:
            s.state[i] = ("program", {"who": body["who"], "until": UNTIL})
        self.answer(200, {"lease": "L1", "until": UNTIL})


class WorkLock(unittest.TestCase):
    def setUp(self):
        self.dc = Dcontroller()
        threading.Thread(target=self.dc.serve_forever, args=(0.02,), daemon=True).start()
        self.dir = tempfile.TemporaryDirectory()
        self.mark = pathlib.Path(self.dir.name) / "mark"
        self.said = io.StringIO()

    def tearDown(self):
        self.dc.shutdown()
        self.dc.server_close()
        self.dir.cleanup()

    def run_it(self, script, locks=("band-live",), silence=0.6, grace=3.0):
        with contextlib.redirect_stderr(self.said):
            return wl.run(self.dc.url, list(locks), "driver", 30, ["bash", "-c", script], look=0.1, silence=silence, grace=grace)

    def later(self, seconds, change):
        t = threading.Timer(seconds, change)
        t.start()
        self.addCleanup(t.cancel)

    def person(self):
        self.dc.state["band-live"] = ("person", {"who": "sound engineer", "until": None})

    def test_the_command_runs_under_the_locks_and_they_go_back(self):
        self.assertEqual(self.run_it(f"touch {self.mark}", ("band-live", "master-live")), 0)
        self.assertTrue(self.mark.exists())
        self.assertEqual(self.dc.taken, [{"locks": ["band-live", "master-live"], "who": "zbynekdrlik/dasio", "reason": "driver", "minutes": 30}])
        self.assertEqual(self.dc.given, ["L1"])

    def test_a_command_that_failed_gives_them_back_and_its_code_is_seen(self):
        self.assertEqual(self.run_it("exit 3"), 3)
        self.assertEqual(self.dc.given, ["L1"])

    def test_a_command_that_is_not_there_gives_them_back(self):
        with contextlib.redirect_stderr(self.said), self.assertRaises(FileNotFoundError):
            wl.run(self.dc.url, ["band-live"], "driver", 30, ["/no/such/program"])
        self.assertEqual(self.dc.given, ["L1"])

    def test_held_by_a_person_means_nothing_runs(self):
        self.person()
        self.assertEqual(self.run_it(f"touch {self.mark}"), wl.NOT_NOW)
        self.assertFalse(self.mark.exists())
        self.assertIn("held by sound engineer", self.said.getvalue())

    def test_no_answer_and_an_answer_that_does_not_read_are_never_free(self):
        for error in ((503, b"starting"), (200, b"<html>"), (200, {"lease": "L1"}), (200, [])):
            self.dc.error = error
            self.assertEqual(self.run_it(f"touch {self.mark}"), wl.NOT_NOW, error)
        self.dc.error = None
        self.assertEqual(wl.run("http://127.0.0.1:1", ["band-live"], "driver", 30, ["touch", str(self.mark)]), wl.NOT_NOW)
        self.assertFalse(self.mark.exists())

    def test_a_person_s_press_stops_the_work_and_all_it_started(self):
        self.later(0.5, self.person)
        began = time.monotonic()
        # The grandchild would write the mark; the trap has its time to put things back.
        code = self.run_it(f"trap 'touch {self.mark}.back; exit 0' TERM; (sleep 2; touch {self.mark}) & sleep 30 & wait")
        self.assertEqual(code, wl.LOST)
        self.assertLess(time.monotonic() - began, 2)
        self.assertTrue(pathlib.Path(f"{self.mark}.back").exists())
        self.assertEqual(self.dc.given, ["L1"])
        time.sleep(1.8)
        self.assertFalse(self.mark.exists())

    def test_what_the_command_left_running_ends_with_it(self):
        self.assertEqual(self.run_it(f"(sleep 0.5; touch {self.mark}) & exit 0"), 0)
        time.sleep(0.8)
        self.assertFalse(self.mark.exists())

    def test_a_command_deaf_to_the_stop_is_killed(self):
        self.later(0.3, self.person)
        began = time.monotonic()
        self.assertEqual(self.run_it("trap '' TERM; while :; do sleep 0.1; done", grace=0.5), wl.LOST)
        self.assertLess(time.monotonic() - began, 5)

    def test_another_hold_of_this_project_is_not_this_one(self):
        self.later(0.3, lambda: self.dc.state.update({"band-live": ("program", {"who": wl.WHO, "until": UNTIL + 60})}))
        self.assertEqual(self.run_it("sleep 30"), wl.LOST)

    def test_one_look_without_an_answer_does_not_stop_the_work_a_longer_silence_does(self):
        self.later(0.3, lambda: setattr(self.dc, "error", (503, b"starting")))
        self.later(0.5, lambda: setattr(self.dc, "error", None))
        self.assertEqual(self.run_it("sleep 1.5"), 0)
        self.dc.state["band-live"] = ("free", None)
        self.later(0.3, lambda: setattr(self.dc, "error", (503, b"starting")))
        self.assertEqual(self.run_it("sleep 30"), wl.LOST)
        self.assertIn("no answer that reads", self.said.getvalue())

    def test_giving_back_is_tried_again(self):
        self.dc.give_errors = 2
        with contextlib.redirect_stderr(self.said):
            wl.give(self.dc.url, "L9", UNTIL, tries=3, pause=0.01)
            self.assertEqual(self.dc.given, ["L9"])
            self.dc.give_errors = 2
            wl.give(self.dc.url, "L9", UNTIL, tries=2, pause=0.01)
        self.assertIn("NOT GIVEN BACK: lease L9", self.said.getvalue())

    def test_the_silence_the_work_may_go_on_in_is_the_contract_s(self):
        self.assertEqual(wl.SILENCE, 10.0)
        self.assertLessEqual(wl.LOOK * 3, wl.SILENCE)

    def program(self, *args):
        env = {**os.environ, "DCONTROLLER_URL": self.dc.url}
        return subprocess.Popen([sys.executable, str(HERE / "work_lock.py"), *args], env=env, stderr=subprocess.PIPE, text=True)

    def code(self, *args):
        p = self.program(*args)
        p.communicate(timeout=10)
        return p.returncode

    def test_a_stop_of_the_program_itself_gives_them_back(self):
        p = self.program("--reason", "driver", "--minutes", "5", "band-live", "--", "bash", "-c", f"touch {self.mark}; sleep 30")
        for _ in range(100):
            if self.mark.exists():
                break
            time.sleep(0.05)
        self.assertTrue(self.mark.exists())
        p.send_signal(signal.SIGTERM)
        self.assertIn("given back", p.communicate(timeout=10)[1])
        self.assertEqual(p.returncode, 128 + signal.SIGTERM)
        self.assertEqual(self.dc.given, ["L1"])

    def test_held_is_true_only_for_our_own_hold_of_all(self):
        self.assertEqual(self.code("--held", "band-live"), wl.NOT_NOW)
        self.dc.state["band-live"] = ("program", {"who": wl.WHO, "until": UNTIL})
        self.assertEqual(self.code("--held", "band-live"), 0)
        self.assertEqual(self.code("--held", "band-live", "master-live"), wl.NOT_NOW)
        self.assertEqual(self.code("--held", "no-such-lock"), wl.NOT_NOW)

    def test_the_wait_ends_when_all_are_free_and_takes_nothing(self):
        self.person()
        self.later(0.3, lambda: self.dc.state.update({"band-live": ("free", None)}))
        with contextlib.redirect_stderr(self.said):
            self.assertEqual(wl.wait_free(self.dc.url, ["band-live", "master-live"], 1, look=0.1), 0)
            self.person()
            self.assertEqual(wl.wait_free(self.dc.url, ["band-live"], 0.005, look=0.1), wl.NOT_NOW)
        self.assertEqual(self.dc.taken, [])

    def test_wrong_arguments_do_nothing(self):
        for args in (["band-live"], ["--reason", "x", "--minutes", "5", "band-live"], ["--held", "band-live", "--", "true"], ["--", "true"]):
            self.assertEqual(self.code(*args), 2, args)
        self.assertEqual(self.dc.taken, [])


if __name__ == "__main__":
    unittest.main()
