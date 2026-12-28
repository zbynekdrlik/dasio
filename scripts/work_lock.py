#!/usr/bin/env python3
"""Work in a venue's Ableton set only under dcontroller's lock for it (dasio#382).

usage: work_lock.py --reason WORDS --minutes N LOCK... -- COMMAND [ARG...]
           takes the locks (all or none), runs COMMAND, gives them back
       work_lock.py --held LOCK...
           exit code 0 only while this project holds every one of them
       work_lock.py --wait-free MINUTES LOCK...
           waits until all of them are free; takes nothing

A person (the sound engineer) takes a lock at once, whoever has it, and an
event of the plan takes every lock. So while COMMAND runs the locks are read
every 3 s. As soon as one is somebody else's, or 10 s passed without an answer
that reads, COMMAND and what it started get SIGTERM (SIGKILL 20 s later) and
the locks go back. No answer is never "free".

The address is dcontroller's: --url or $DCONTROLLER_URL. The contract is
docs/work-locks.md in zbynekdrlik/dcontroller.

Exit code: COMMAND's own; 75 when the locks were not to be had (COMMAND never
ran, or --wait-free ran out of time), 76 when they were lost under it.
"""

import argparse
import http.client
import json
import os
import signal
import subprocess
import sys
import time
import urllib.error
import urllib.request

WHO = "zbynekdrlik/dasio"
NOT_NOW = 75
LOST = 76
#: Seconds between two looks, and without a readable answer before the work stops (the contract's 10 s).
LOOK = 3.0
SILENCE = 10.0
#: Seconds COMMAND has to put things back after SIGTERM.
GRACE = 20.0


class Refused(Exception):
    """dcontroller answered, and not with what was asked for."""


def say(words):
    print(f"work lock: {words}", file=sys.stderr, flush=True)


def ask(url, path, body=None, timeout=4.0):
    """The JSON `path` answers. `Refused` = an answer that says no, `OSError`/`ValueError` = no answer that reads."""
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(url.rstrip("/") + path, data=data, headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=timeout) as answer:
            return json.load(answer)
    except urllib.error.HTTPError as e:
        words = e.read().decode(errors="replace").strip()
        if e.code in (400, 409, 422):
            try:
                words = json.loads(words)["why"]
            except (ValueError, KeyError, TypeError):
                pass
            raise Refused(f"{e.code}: {words}") from e
        raise OSError(f"{e.code}: {words}") from e
    except http.client.HTTPException as e:
        raise OSError(f"{type(e).__name__}: {e}") from e


def states(url, names):
    """The named locks as they stand now, by name. A lock the venue does not have is an error, never free."""
    answer = ask(url, "/api/locks")
    try:
        there = {lock["id"]: (lock["state"], lock["holder"] or {}) for lock in answer["locks"]}
        return {name: there[name] for name in names}
    except (KeyError, TypeError) as e:
        raise ValueError(f"the answer does not read: {type(e).__name__} {e}") from e


def not_ours(stand, until=None):
    """Who has one of the locks that is not ours, in words; None while all are. `until` = of this very hold."""
    for name, (state, holder) in stand.items():
        if state != "program" or holder.get("who") != WHO or (until is not None and holder.get("until") != until):
            return f"{name}: {state} {holder.get('who') or ''}".rstrip()
    return None


def stop(child, grace):
    """Ends COMMAND and everything in its group."""
    for sig, wait in ((signal.SIGTERM, grace), (signal.SIGKILL, 5.0)):
        try:
            os.killpg(child.pid, sig)
        except ProcessLookupError:
            break
        try:
            child.wait(wait)
        except subprocess.TimeoutExpired:
            continue
    child.wait()


def watch(url, names, until, child, look, silence, grace):
    """Waits for COMMAND, the locks looked at every `look` seconds. Its exit code, or LOST."""
    good = time.monotonic()
    while True:
        try:
            return child.wait(look)
        except subprocess.TimeoutExpired:
            pass
        why = None
        try:
            why = not_ours(states(url, names), until)
            good = time.monotonic()
        except (OSError, ValueError, Refused) as e:
            if time.monotonic() - good + look > silence:
                why = f"no answer that reads ({e})"
        if why:
            say(f"LOST, {why}: the work stops")
            stop(child, grace)
            return LOST


def give(url, lease, until, tries=4, pause=2.0):
    for n in range(tries):
        try:
            ask(url, "/api/locks/give", {"lease": lease})
            say("given back")
            return
        except (OSError, ValueError, Refused) as e:
            say(f"not given back ({e})")
        if n + 1 < tries:
            time.sleep(pause)
    say(f"NOT GIVEN BACK: lease {lease}, over by itself at {time.strftime('%H:%M:%S', time.localtime(until))}")


def run(url, names, reason, minutes, command, look=LOOK, silence=SILENCE, grace=GRACE):
    try:
        got = ask(url, "/api/locks/take", {"locks": names, "who": WHO, "reason": reason, "minutes": minutes})
        lease, until = got["lease"], got["until"]
    except (OSError, ValueError, KeyError, TypeError, Refused) as e:
        say(f"not now, nothing done: {e}")
        return NOT_NOW
    say(f"{', '.join(names)} until {time.strftime('%H:%M:%S', time.localtime(until))}, lease {lease}")
    child = None
    try:
        child = subprocess.Popen(command, start_new_session=True)
        code = watch(url, names, until, child, look, silence, grace)
        return code if code >= 0 else 128 - code
    finally:
        # What COMMAND left running would work on without the lock.
        if child is not None:
            stop(child, grace)
        give(url, lease, until)


def wait_free(url, names, minutes, look=LOOK * 5):
    end = time.monotonic() + 60 * minutes
    last = None
    while True:
        try:
            stand = states(url, names)
            busy = [f"{name}: {state} {holder.get('who') or ''}".rstrip() for name, (state, holder) in stand.items() if state != "free"]
        except (OSError, ValueError, Refused) as e:
            busy = [f"no answer that reads ({e})"]
        if busy != last:
            say("; ".join(busy) or "free")
            last = busy
        if not busy:
            return 0
        if time.monotonic() + look > end:
            return NOT_NOW
        time.sleep(look)


def parse(args):
    command = []
    if "--" in args:
        at = args.index("--")
        args, command = args[:at], args[at + 1 :]
    p = argparse.ArgumentParser(usage=__doc__.split("\n\n")[1].removeprefix("usage: "))
    p.add_argument("--url", default=os.environ.get("DCONTROLLER_URL"))
    p.add_argument("--reason")
    p.add_argument("--minutes", type=int)
    p.add_argument("--held", action="store_true")
    p.add_argument("--wait-free", type=float, metavar="MINUTES")
    p.add_argument("locks", nargs="+")
    a = p.parse_args(args)
    if not a.url:
        p.error("no --url and no $DCONTROLLER_URL")
    looks_only = a.held or a.wait_free is not None
    if looks_only and command:
        p.error("--held and --wait-free run no COMMAND")
    if not looks_only and not (command and a.reason and a.minutes):
        p.error("--reason, --minutes and -- COMMAND go together")
    return a, command


def interrupted(signum, _frame):
    raise SystemExit(128 + signum)


def main(args):
    a, command = parse(args)
    if a.held:
        try:
            why = not_ours(states(a.url, a.locks))
        except (OSError, ValueError, Refused) as e:
            why = f"no answer that reads ({e})"
        if why:
            say(f"not ours, {why}")
        return NOT_NOW if why else 0
    if a.wait_free is not None:
        return wait_free(a.url, a.locks, a.wait_free)
    # The session's own stop gives the locks back too.
    for sig in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, interrupted)
    return run(a.url, a.locks, a.reason, a.minutes, command)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
