#!/usr/bin/env python3
"""Tests of the csw_*.py trace readers (dasio#207) against a small synthetic cut, fixtures/mini.cut.

The cut has one process (daw.exe, pid 100) with an audio thread (tid 1000, started in a card's ASIO dll, one
switch-in per 1.5 ms on CPU 8), a worker named AudioCalc (tid 1001), and a GUI thread of other.exe (tid 2000).
The audio thread waits on a kernel resource from 45.4 ms to 54.0 ms (a gap of 9 ms), readied at 53.9 ms while
other.exe:2000 runs on CPU 9. The worker waits 0.8 ms on a kernel resource, readied by the same thread.
"""
import contextlib
import io
import pathlib
import random
import re
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import csw_an  # noqa: E402
import csw_dpc  # noqa: E402
import csw_dump  # noqa: E402
import csw_res  # noqa: E402
import csw_smp  # noqa: E402
import csw_stk  # noqa: E402
import cutlib  # noqa: E402

CUT = str(HERE / "fixtures" / "mini.cut")


READERS = [csw_an, csw_res, csw_smp, csw_stk, csw_dump]


def args_for(tool, path, image):
    """The command line of a reader for one image, whatever its positional arguments are."""
    if tool is csw_dump:
        return [path, "40", "50", "--proc", image]
    return [path, "--proc", image]


class Temp(unittest.TestCase):
    def cut_file(self, text):
        """Write a cut to a temp file (removed when the test ends)."""
        f = tempfile.NamedTemporaryFile("w", suffix=".cut", delete=False, encoding="utf-8", newline="\n")
        f.write(text)
        f.close()
        self.addCleanup(pathlib.Path(f.name).unlink)
        return f.name


def fixture_text():
    return pathlib.Path(CUT).read_text(encoding="utf-8")


def run(tool, *args):
    """Run a tool's main() on the fixture; return (exit code, stdout)."""
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = tool.main([*args])
    return code, out.getvalue()


class Analyse(Temp):
    def test_finds_the_gap_and_the_audio_thread_given_tid(self):
        code, out = run(csw_an, CUT, "--proc", "daw.exe", "--tid", "1000")
        self.assertEqual(code, 0)
        self.assertIn("audio thread taken: daw.exe:1000", out)
        self.assertIn("gaps >= 3.0 ms: 1", out)
        self.assertRegex(out, r"9\.00 ms\s+from\s+45\.000 to\s+54\.000")
        self.assertIn("audio thread out at 45.400 on cpu8: Waiting/WrResource", out)
        self.assertIn("audio thread readied at 53.900 on cpu9 by other.exe:2000(gui)", out)

    def test_picks_the_most_regular_thread_without_tid(self):
        code, out = run(csw_an, CUT, "--proc", "daw.exe")
        self.assertEqual(code, 0)
        self.assertIn("audio thread taken: daw.exe:1000", out)

    def test_a_gap_limit_above_the_gap_lists_none(self):
        code, out = run(csw_an, CUT, "--proc", "daw.exe", "--tid", "1000", "--gap", "10")
        self.assertEqual(code, 0)
        self.assertIn("gaps >= 10.0 ms: 0", out)

    def test_unknown_process_is_an_error(self):
        code, out = run(csw_an, CUT, "--proc", "nothere.exe")
        self.assertEqual(code, 1)
        self.assertIn("no process nothere.exe in the cut", out)

    def test_tag_renames_the_image(self):
        _, out = run(csw_an, CUT, "--proc", "daw.exe", "--tid", "1000", "--tag", "MASTER=daw.exe", "--tag", "GUI=other.exe")
        self.assertIn("audio thread taken: MASTER:1000", out)
        self.assertIn("by GUI:2000(gui)", out)
        self.assertNotIn("daw.exe:1000", out)


class Resources(Temp):
    def test_lists_a_wrresource_wait_with_duration_and_waker(self):
        code, out = run(csw_res, CUT, "--proc", "daw.exe")
        self.assertEqual(code, 0)
        worker = next(line for line in out.splitlines() if "AudioCalc" in line and "WrResource" in line)
        self.assertRegex(worker, r"\b800 us at\s+20\.000 ms")
        self.assertIn("made ready by other.exe:2000(gui)", worker)
        audio = next(line for line in out.splitlines() if "8600 us" in line)
        self.assertIn("45.400 ms", audio)
        self.assertIn("last sample card_asio.dll+2000 (0.20 ms before)", audio)

    def test_longest_wait_comes_first(self):
        _, out = run(csw_res, CUT, "--proc", "daw.exe")
        self.assertLess(out.index("8600 us"), out.index("800 us"))

    def test_waits_for_work_are_not_listed(self):
        # 60 switch-outs with UserRequest, only the two WrResource waits are listed
        _, out = run(csw_res, CUT, "--proc", "daw.exe")
        self.assertIn("the long ones (2)", out)
        self.assertNotIn("UserRequest", out)

    def test_min_us_hides_the_short_wait(self):
        _, out = run(csw_res, CUT, "--proc", "daw.exe", "--min-us", "1000")
        self.assertIn("the long ones (1)", out)
        self.assertNotIn(" 800 us", out)


    CHAIN = "\n".join([
        "P,1,100,4,daw.exe",
        "P,1,4,0,System",
        "T,1,100,1001,10001000,15,AudioCalc",
        "T,1,100,1002,30005000,15,MainThread",
        "T,1,4,4000,FFFFF80000200100,15,",
        "M,10,100,10000000,100000,\\Device\\HarddiskVolume3\\Program Files\\card\\card_asio.dll",
        "M,10,4,FFFFF80000000000,100000,\\SystemRoot\\system32\\ntoskrnl.exe",
        "M,10,4,FFFFF80000200000,100000,\\SystemRoot\\system32\\drivers\\gpu.sys",
        # the GPU thread runs, waits (Executive), is made ready by nobody the cut knows, runs again
        "C,1000,10,4000,0,15,0,0,2,0",
        "C,2000,10,0,4000,0,15,0,5,0",
        "R,29000,11,4000,4294967295,4294967295,0,1",
        "C,30000,10,4000,0,15,0,0,2,0",
        # MainThread runs, then waits on a push lock (28) while it holds the window lock
        "C,5000,9,1002,0,15,0,0,2,0",
        "C,8000,9,0,1002,0,15,28,5,0",
        # the worker runs, then waits on the window lock (WrResource 27)
        "C,10000,8,1001,0,15,0,0,2,0",
        "C,20000,8,0,1001,0,15,27,5,0",
        # the GPU thread makes MainThread ready, MainThread makes the worker ready
        "R,40000,10,1002,4294967295,4294967295,0,1",
        "C,41000,9,1002,0,15,0,0,2,0",
        "R,45000,9,1001,4294967295,4294967295,0,1",
        "C,46000,8,1001,0,15,0,0,2,0",
        "C,50000,8,0,1001,0,15,6,5,0",
        "",
    ])

    def test_a_long_wait_shows_its_holder_chain(self):
        _, out = run(csw_res, self.cut_file(self.CHAIN), "--proc", "daw.exe")
        lines = out.splitlines()
        i = next(n for n, line in enumerate(lines) if "2600 us at" in line)
        self.assertIn("WrResource", lines[i])
        self.assertIn("made ready by daw.exe:1002(MainThread)", lines[i])
        self.assertIn("holder: daw.exe:1002(MainThread) [start 30005000] had waited WrPushLock 3300 us "
                      "(0.800 .. 4.100 ms), made ready by System:4000", lines[i + 1])
        self.assertIn("holder: System:4000 [start gpu.sys+100] had waited Executive 2800 us (0.200 .. 3.000 ms), "
                      "made ready by ?", lines[i + 2])
        self.assertNotIn("holder:", lines[i + 3] if i + 3 < len(lines) else "")

    def test_chain_zero_prints_no_holder(self):
        _, out = run(csw_res, self.cut_file(self.CHAIN), "--proc", "daw.exe", "--chain", "0")
        self.assertIn("2600 us at", out)
        self.assertNotIn("holder:", out)

    HEAD = [
        "P,1,100,4,daw.exe",
        "P,1,4,0,System",
        "T,1,100,1001,10001000,15,AudioCalc",
        "T,1,100,1002,30005000,15,MainThread",
        "T,1,100,1003,30005000,15,Other",
        "T,1,4,4000,FFFFF80000200100,15,",
        "M,10,100,10000000,100000,\\Device\\HarddiskVolume3\\Program Files\\card\\card_asio.dll",
        "M,10,4,FFFFF80000000000,100000,\\SystemRoot\\system32\\ntoskrnl.exe",
        "M,10,4,FFFFF80000200000,100000,\\SystemRoot\\system32\\drivers\\gpu.sys",
        # the worker waits on the window lock 1.0 .. 4.6 ms
        "C,10000,8,1001,0,15,0,0,2,0",
        "C,20000,8,0,1001,0,15,27,5,0",
        "C,46000,8,1001,0,15,0,0,2,0",
        "C,50000,8,0,1001,0,15,6,5,0",
    ]

    def chain_out(self, rows, *more):
        _, out = run(csw_res, self.cut_file("\n".join(self.HEAD + rows + [""])), "--proc", "daw.exe", *more)
        return [line.strip() for line in out.splitlines() if line.strip().startswith("holder:")]

    def test_a_preemption_at_one_stamp_with_the_switch_in_is_no_wait(self):
        # MainThread waits 0.8 .. 4.1 ms, runs 4.1 .. 4.3, is preempted at 4.3 and switched in on CPU 7 at the
        # same stamp. Its switch before the 4.3 switch-in is the preemption, not the wait that ended at 4.1.
        held = self.chain_out([
            "C,5000,9,1002,0,15,0,0,2,0",
            "C,8000,9,0,1002,0,15,28,5,0",
            "C,30000,10,4000,0,15,0,0,2,0",
            "R,40000,10,1002,4294967295,4294967295,0,1",
            "C,41000,9,1002,0,15,0,0,2,0",
            "C,43000,7,1002,0,15,0,0,2,0",
            "C,43000,9,0,1002,0,15,32,1,0",
            "R,45000,7,1001,4294967295,4294967295,0,1",
        ])
        self.assertEqual(held, ["holder: daw.exe:1002(MainThread) [start 30005000] ran from 4.300 ms (Ready, not a wait)"])

    def test_the_chain_stops_at_an_idle_waker(self):
        held = self.chain_out([
            "C,100,11,0,0,0,0,0,2,0",
            "C,5000,9,1002,0,15,0,0,2,0",
            "C,8000,9,0,1002,0,15,28,5,0",
            "R,40000,11,1002,4294967295,4294967295,0,1",
            "C,41000,9,1002,0,15,0,0,2,0",
            "R,45000,9,1001,4294967295,4294967295,0,1",
        ], "--chain", "5")
        self.assertEqual(len(held), 1)
        self.assertTrue(held[0].endswith("made ready by idle"), held[0])

    def test_the_chain_stops_at_a_thread_already_in_it(self):
        # Other made MainThread ready at 3.0 ms; Other had been made ready by MainThread at 0.15 ms
        held = self.chain_out([
            "C,1000,9,1002,0,15,0,0,2,0",
            "C,500,10,1003,0,15,0,0,2,0",
            "C,1100,10,0,1003,0,15,27,5,0",
            "R,1500,9,1003,4294967295,4294967295,0,1",
            "C,1600,10,1003,0,15,0,0,2,0",
            "C,2000,9,0,1002,0,15,27,5,0",
            "R,30000,10,1002,4294967295,4294967295,0,1",
            "C,31000,9,1002,0,15,0,0,2,0",
            "R,45000,9,1001,4294967295,4294967295,0,1",
        ], "--chain", "5")
        self.assertEqual(len(held), 2, held)
        self.assertIn("daw.exe:1002(MainThread) [start 30005000] had waited WrResource 2900 us", held[0])
        self.assertIn("made ready by daw.exe:1003(Other)", held[0])
        self.assertIn("daw.exe:1003(Other) [start 30005000] had waited WrResource 50 us", held[1])
        self.assertTrue(held[1].endswith("made ready by daw.exe:1002(MainThread)"), held[1])

    def test_a_ready_from_before_the_wait_is_not_its_waker(self):
        held = self.chain_out([
            "C,1000,10,4000,0,15,0,0,2,0",
            "R,3000,10,1002,4294967295,4294967295,0,1",
            "C,5000,9,1002,0,15,0,0,2,0",
            "C,8000,9,0,1002,0,15,28,5,0",
            "C,41000,9,1002,0,15,0,0,2,0",
            "R,45000,9,1001,4294967295,4294967295,0,1",
        ])
        self.assertEqual(len(held), 1)
        self.assertTrue(held[0].endswith("(0.800 .. 4.100 ms), made ready by ?"), held[0])

    def test_chain_stops_at_its_step_count(self):
        _, out = run(csw_res, self.cut_file(self.CHAIN), "--proc", "daw.exe", "--chain", "1")
        self.assertEqual(out.count("holder:"), 1)
        self.assertIn("holder: daw.exe:1002(MainThread)", out)

    def test_audio_module_option_adds_a_thread_start_to_look_at(self):
        # tid 1002 (MainThread) starts in an address no module holds; without the option it is not an audio thread
        _, out = run(csw_res, CUT, "--proc", "daw.exe")
        self.assertIn("daw.exe pid 100: 2 audio threads", out)
        _, out = run(csw_res, CUT, "--proc", "daw.exe", "--audio-module", "30005000")
        self.assertIn("daw.exe pid 100: 3 audio threads", out)


class Stacks(Temp):
    def test_groups_a_kernel_and_user_stack_by_stamp(self):
        code, out = run(csw_stk, CUT, "--proc", "daw.exe")
        self.assertEqual(code, 0)
        # K rows 5 (two parts for each of two stamps of daw.exe, one of other.exe); two stacks after merging by stamp
        self.assertIn("K rows 5", out)
        self.assertIn("stacks of those threads after a WrResource wait: 2", out)
        block = out[out.index("x1  daw.exe asio"):]
        self.assertIn("waited us: max 8600", block)
        self.assertIn("kernel: ntoskrnl.exe > card.sys", block)
        self.assertRegex(block, r"user \(the longest, 8600 us at 54\.000 ms, tid 1000\):\s+card_asio\.dll\+3000\s+card_asio\.dll\+4000")

    def test_other_processes_stacks_are_left_out(self):
        _, out = run(csw_stk, CUT, "--proc", "daw.exe")
        self.assertNotIn("other.exe", out)
        _, out = run(csw_stk, CUT, "--proc", "other.exe")
        self.assertIn("stacks of those threads after a WrResource wait: 0", out)

    def test_needs_a_process(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            csw_stk.main([CUT])


class Samples(Temp):
    def test_counts_samples_per_module_and_lists_both_waits(self):
        code, out = run(csw_smp, CUT, "--proc", "daw.exe", "--proc", "other.exe")
        self.assertEqual(code, 0)
        self.assertRegex(out, r"daw\.exe audio threads \(2\): samples user 1, kernel 2")
        self.assertIn("user modules: card_asio.dll x1", out)
        self.assertIn("WrResource waits of the processes' threads: 3", out)
        self.assertRegex(out, r"x\s+1 total\s+8600 us\s+daw\.exe:1000\s+made ready by other\.exe:2000\(gui\)")


class Dump(Temp):
    def test_lists_rows_in_the_window_only(self):
        code, out = run(csw_dump, CUT, "44", "55", "--proc", "daw.exe", "--cpus", "8-9")
        self.assertEqual(code, 0)
        self.assertIn("45.200 cpu 8 SAMPLE daw.exe:1000 at card_asio.dll+2000", out)
        self.assertIn("50.000 cpu 9 DPC    card.sys+20", out)
        self.assertIn("53.900 cpu 9 READY  daw.exe:1000 by other.exe:2000(gui)", out)
        self.assertNotIn("43.900", out)
        self.assertNotIn("55.500", out)

    def test_names_what_ran_before_the_window(self):
        _, out = run(csw_dump, CUT, "44", "55", "--proc", "daw.exe", "--cpus", "8-9")
        self.assertIn("cpu9: other.exe:2000(gui)", out.splitlines()[0])


class DpcGaps(Temp):
    """dasio#333: AbleSet's send held CPU 0 for 1.4 ms, and the network card's DPC waited."""
    NDIS, TCPIP, NT = 0xFFFFF80010000000, 0xFFFFF80020000000, 0xFFFFF80030000000
    CLOCK = 7_000_000_000  # the performance counter at the cut's zero

    def cut(self, starts=True, switches="C,9000,0,3000,0,8,0,0,0,0 C,23000,0,40,3000,8,8,0,1,0", stacks=True):
        """The card's DPC on CPU 0 every 100 us for 3 ms, each 5 us long, but none from 1.005 to 2.400 ms."""
        rows = [f"M,3,4,{b:X},100000,C:\\Windows\\System32\\drivers\\{n}"
                for b, n in ((self.NDIS, "ndis.sys"), (self.TCPIP, "tcpip.sys"), (self.NT, "ntoskrnl.exe"))]
        rows += ["P,3,300,1,player.exe", "P,3,4,0,System", "T,3,300,3000,7FF600001000,8,main", "T,3,4,40,0,8,"]

        def dpc(cpu, start, us, addr):
            end = start + us * 10
            rows.append(f"D,{end},{cpu},{addr:X},66" + (f",{end - us * 10 + self.CLOCK}" if starts else ""))

        for t in [*range(0, 10001, 1000), *range(24000, 30001, 1000)]:
            dpc(0, t, 5, self.NDIS + 0x77E0)
        dpc(0, 12000, 40, self.NT + 0x10)
        dpc(0, 25100, 60, self.NT + 0x10)  # longer, after the gap
        dpc(3, 500, 0, self.NT + 0x10)
        dpc(3, 13000, 90, self.NT + 0x10)  # longer, on another CPU
        dpc(3, 20000, 10, self.NT + 0x10)
        # The card's interrupt routine still runs in the gap: only its DPC counts.
        rows.append(f"I,17010,0,{self.NDIS + 0x10:X}" + (f",{17000 + self.CLOCK}" if starts else ""))
        rows.append(f"I,15010,1,{self.NT + 0x20:X}" + (f",{15000 + self.CLOCK}" if starts else ""))
        rows += [*switches.split(), "C,15000,1,40,0,8,0,0,0,0"]
        if stacks:
            rows += [f"K,5000,0,300,3000,3,{self.TCPIP + 1:X}",
                     f"K,16000,0,300,3000,1,{self.NT + 1:X};{self.NDIS + 1:X};{self.TCPIP + 1:X};{self.TCPIP + 2:X};{self.NT + 1:X}",
                     "K,16000,0,300,3000,1,7FF600001000",  # the user part of the same stack
                     f"K,16000,1,4,41,2,{self.NT + 1:X}",
                     # The same thread, moved to CPU 1 meanwhile: not what held CPU 0.
                     f"K,16500,1,300,3000,4,{self.TCPIP + 1:X}",
                     f"K,23500,0,4,40,5,{self.NT + 1:X}"]
        return self.cut_file("\n".join(rows) + "\n")

    def test_names_the_thread_and_the_code_that_held_the_cpu(self):
        code, out = run(csw_dpc, self.cut(), "--module", "ndis.sys")
        self.assertEqual(code, 0)
        self.assertIn("cpu0: 18 DPCs of ndis.sys, gaps >= 200 us: 1", out)
        self.assertIn("1.005 ms,   1395 us: on it player.exe:3000(main), then System:40; "
                      "longest other DPC ntoskrnl.exe 40 us", out)
        self.assertIn("           1 x ntoskrnl.exe < ndis.sys < tcpip.sys < ntoskrnl.exe\n", out)
        self.assertIn("           1 x ntoskrnl.exe\n", out, "the thread switched in during the gap")
        self.assertEqual(out.count(" x "), 2, "no user part, no stack of another CPU or from before the gap")
        self.assertRegex(out, r"cpu 0 DPC ndis\.sys +n +18 total +0\.1 ms longest +5 us")
        self.assertRegex(out, r"cpu 1 ISR ntoskrnl\.exe +n +1 ")
        self.assertRegex(out, r"cpu 3 DPC ntoskrnl\.exe +n +3 total +0\.1 ms longest +90 us")

    def test_names_the_thread_of_a_cpu_with_no_switch_before_the_gap(self):
        def held(**kw):
            _, out = run(csw_dpc, self.cut(**kw), "--module", "ndis.sys")
            return out.partition("1395 us: on it ")[2].partition(";")[0]

        self.assertEqual(held(switches="C,23000,0,40,3000,8,8,0,1,0"), "player.exe:3000(main), then System:40")
        self.assertEqual(held(switches=""), "player.exe:3000(main)", "from the CPU's first stack")
        self.assertEqual(held(switches="", stacks=False), "an unknown thread")

    def test_a_limit_above_the_gap_or_another_cpu_lists_none(self):
        _, out = run(csw_dpc, self.cut(), "--module", "NDIS.SYS", "--min-us", "1400")
        self.assertIn("gaps >= 1400 us: 0", out)
        code, out = run(csw_dpc, self.cut(), "--module", "ndis.sys", "--cpu", "3")
        self.assertEqual((code, out.splitlines()[-1]), (1, "no DPC of ndis.sys on cpu3 in the cut"))

    def test_a_cut_without_start_times_says_so(self):
        code, out = run(csw_dpc, self.cut(starts=False), "--module", "ndis.sys")
        self.assertEqual(code, 1)
        self.assertIn("no DPC or ISR with a start time in the cut", out)


class Lib(Temp):
    def test_tag_parsing(self):
        self.assertEqual(cutlib.parse_tags(["A=Foo.exe"]), {"foo.exe": "A"})
        self.assertEqual(cutlib.parse_tags([]), {})
        with self.assertRaises(SystemExit):
            cutlib.parse_tags(["nonsense"])

    def test_module_lookup_splits_kernel_and_user_addresses(self):
        cut = cutlib.load(CUT)
        self.assertEqual(cut.mod(100, 0x10002000), "card_asio.dll+2000")
        self.assertEqual(cut.mod(0, 0xFFFFF80000200010), "card.sys+10")
        self.assertTrue(re.fullmatch(r"[0-9a-f]+", cut.mod(100, 0x5000)))


def tid_rows(tid, pid, name):
    return f"T,1,{pid},{tid},10001000,15,{name}"


class Findings(Temp):
    """Edge cases found in review: unknown process, damaged cuts, several pids of one image, option handling."""

    def test_unknown_process_ends_with_exit_1_in_every_reader(self):
        for tool in READERS:
            with self.subTest(tool=tool.__name__):
                code, out = run(tool, *args_for(tool, CUT, "nothere.exe"))
                self.assertEqual(code, 1)
                self.assertIn("no process nothere.exe in the cut", out)

    def test_one_missing_image_of_several_ends_with_exit_1(self):
        for tool in (csw_smp, csw_stk):
            code, out = run(tool, CUT, "--proc", "daw.exe", "--proc", "nothere.exe")
            self.assertEqual(code, 1)
            self.assertIn("no process nothere.exe in the cut", out)

    def test_empty_cut_ends_with_exit_1_not_a_traceback(self):
        path = self.cut_file("")
        for tool in READERS:
            with self.subTest(tool=tool.__name__):
                code, out = run(tool, *args_for(tool, path, "daw.exe"))
                self.assertEqual(code, 1)
                self.assertIn("no process daw.exe in the cut", out)

    def test_truncated_last_row_is_skipped_and_counted(self):
        path = self.cut_file(fixture_text() + "C,123,4")
        for tool in READERS:
            with self.subTest(tool=tool.__name__):
                code, out = run(tool, *args_for(tool, path, "daw.exe"))
                self.assertEqual(code, 0)
                self.assertIn("1 malformed rows skipped", out)

    def test_clean_cut_prints_no_malformed_line(self):
        for tool in READERS:
            _, out = run(tool, *args_for(tool, CUT, "daw.exe"))
            self.assertNotIn("malformed", out)

    def test_several_garbage_rows_are_all_counted_and_the_good_rows_still_read(self):
        # each reader counts only the row kinds it reads: csw_res not K, csw_stk not S
        path = self.cut_file(fixture_text() + "C,x,y\nS,1\nK,5\nM,1,2\nT,1\n")
        code, out = run(csw_res, path, "--proc", "daw.exe")
        self.assertEqual(code, 0)
        self.assertIn("4 malformed rows skipped", out)
        self.assertIn("the long ones (2)", out)
        code, out = run(csw_stk, path, "--proc", "daw.exe")
        self.assertEqual(code, 0)
        self.assertIn("4 malformed rows skipped", out)
        self.assertIn("stacks of those threads after a WrResource wait: 2", out)

    def test_every_pid_of_an_image_is_read(self):
        # a dead earlier daw.exe (pid 101) with an audio worker that waited 2 ms on a kernel resource
        extra = ("P,1,101,4,daw.exe\n" + tid_rows(1010, 101, "AudioCalc") + "\n"
                 + "M,10,101,10000000,100000,\\Device\\X\\card_asio.dll\n"
                 + "C,600000,12,1010,0,15,0,0,2,0\nC,610000,12,0,1010,0,15,27,5,0\nC,630000,12,1010,0,15,0,0,2,0\n"
                 + "S,615000,12,1010,10002000\n")
        path = self.cut_file(fixture_text() + extra)
        _, out = run(csw_res, path, "--proc", "daw.exe")
        self.assertIn("daw.exe pid 100,101: 3 audio threads", out)
        self.assertRegex(out, r"2000 us at\s+61\.000 ms\s+daw\.exe:1010\(AudioCalc\)\s+WrResource")
        _, out = run(csw_smp, path, "--proc", "daw.exe")
        self.assertRegex(out, r"daw\.exe audio threads \(3\): samples user 2")

    def test_audio_thread_guess_follows_period_ms(self):
        rows = ["P,1,10,4,p.exe", tid_rows(11, 10, ""), tid_rows(12, 10, "")]
        for k in range(60):
            for tid, step in ((11, 1.0), (12, 2.0)):
                ms = k * step
                rows.append(f"C,{int(ms * 10000)},3,{tid},0,15,0,0,2,0")
                rows.append(f"C,{int(ms * 10000) + 1000},3,0,{tid},0,15,6,5,0")
        path = self.cut_file("\n".join(rows) + "\n")
        _, out = run(csw_an, path, "--proc", "p.exe")
        self.assertIn("audio thread taken: p.exe:11", out)      # 1.0 ms is nearer the default 1.3333 than 2.0
        _, out = run(csw_an, path, "--proc", "p.exe", "--period-ms", "2.0")
        self.assertIn("audio thread taken: p.exe:12", out)

    def test_timeline_trim_matches_whole_tids_not_substrings(self):
        rows = ["P,1,10,4,p.exe", tid_rows(123, 10, "audio"), tid_rows(1234, 10, "other")]
        for k in range(10):
            ms = k * 1.5 if k < 5 else 20.0 + k * 1.5       # a gap of about 14 ms after 6.0 ms
            rows.append(f"C,{int(ms * 10000)},3,123,0,15,0,0,2,0")
            rows.append(f"C,{int(ms * 10000) + 1000},3,0,123,0,15,6,5,0")
        for k in range(8):
            ms = 8.0 + k
            rows.append(f"C,{int(ms * 10000)},4,1234,0,15,0,0,2,0")
            rows.append(f"C,{int(ms * 10000) + 1000},4,0,1234,0,15,6,5,0")
        path = self.cut_file("\n".join(rows) + "\n")
        _, out = run(csw_an, path, "--proc", "p.exe", "--tid", "123", "--timeline", "30")
        timeline = out[out.index("=== timeline"):out.index("=== inside the gap")]
        self.assertIn("showing the audio thread's and the card's only", timeline)
        self.assertIn("p.exe:123(audio)", timeline)
        self.assertNotIn("p.exe:1234", timeline)

    def test_from_and_to_limit_the_gaps(self):
        _, out = run(csw_an, CUT, "--proc", "daw.exe", "--tid", "1000", "--from", "50", "--to", "99")
        self.assertIn("gaps >= 3.0 ms: 0", out)
        _, out = run(csw_an, CUT, "--proc", "daw.exe", "--tid", "1000", "--from", "40", "--to", "46")
        self.assertIn("gaps >= 3.0 ms: 1", out)

    def test_tids_option_describes_threads_and_names_a_missing_one(self):
        _, out = run(csw_res, CUT, "--proc", "daw.exe", "--tids", "1000,9999")
        self.assertIn("thread 1000: daw.exe:1000 base pri 15 start card_asio.dll+1000; samples: [('card_asio.dll', 1)", out)
        self.assertIn("thread 9999: not in the thread list", out)

    def test_wait_without_a_switch_in_is_still_out_not_minus_one(self):
        _, out = run(csw_res, CUT, "--proc", "daw.exe")
        self.assertIn("WrResource           still out at the cut's end x1", out)
        self.assertIn("still out at the cut's end (1):", out)
        self.assertRegex(out, r"out at\s+98\.000 ms\s+daw\.exe:1001\(AudioCalc\)")
        self.assertNotIn("-1 us", out)
        self.assertIn("the long ones (2)", out)

    def test_kernel_samples_split_ntoskrnl_from_other_kernel_modules(self):
        _, out = run(csw_smp, CUT, "--proc", "daw.exe")
        self.assertIn("kernel modules: ntoskrnl.exe x1, card.sys x1", out)
        self.assertIn("kernel non-ntoskrnl addresses: card.sys+500 x1", out)


class DumpOptions(Temp):
    def test_all_adds_wakeups_of_other_processes_on_the_cpus(self):
        _, plain = run(csw_dump, CUT, "40", "56", "--proc", "daw.exe", "--cpus", "8-9")
        _, every = run(csw_dump, CUT, "40", "56", "--proc", "daw.exe", "--cpus", "8-9", "--all")
        self.assertNotIn("READY  other.exe:2000", plain)
        self.assertIn("41.000 cpu 9 READY  other.exe:2000(gui) by other.exe:2000(gui)", every)

    def test_no_samples_drops_the_sample_rows(self):
        _, with_s = run(csw_dump, CUT, "44", "56", "--proc", "daw.exe", "--cpus", "8-9")
        _, without = run(csw_dump, CUT, "44", "56", "--proc", "daw.exe", "--cpus", "8-9", "--no-samples")
        self.assertIn("SAMPLE", with_s)
        self.assertNotIn("SAMPLE", without)
        self.assertIn("SWITCH", without)

    def test_a_single_cpu_lists_only_that_cpu(self):
        _, out = run(csw_dump, CUT, "40", "56", "--proc", "daw.exe", "--cpus", "9")
        self.assertIn("running at the start: cpu9: ", out)
        self.assertNotIn("cpu8", out)
        self.assertIn("50.000 cpu 9 DPC", out)
        self.assertNotIn(" cpu 8 SAMPLE", out)

    def test_a_range_lists_each_cpu_of_it(self):
        _, out = run(csw_dump, CUT, "40", "56", "--proc", "daw.exe", "--cpus", "8-9")
        self.assertIn("cpu8: ", out.splitlines()[0])
        self.assertIn("cpu9: ", out.splitlines()[0])

    def test_bad_cpus_is_a_usage_error(self):
        for bad in ("a-b", "9-8"):
            with self.subTest(cpus=bad), contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                csw_dump.main([CUT, "40", "56", "--proc", "daw.exe", "--cpus", bad])


class OwnCpus(unittest.TestCase):
    """A script of ours that pins itself reads the PC's profile (dasio#24): on mbc CPU 0 is the USB Dante card's alone."""

    SCRIPTS = ("tone-trigger.ps1", "etl-cut.ps1")

    def test_no_script_has_the_processors_written_in(self):
        for f in sorted(HERE.glob("*.ps1")):
            with self.subTest(script=f.name):
                self.assertIsNone(re.search(r"ProcessorAffinity\s*=\s*\d", f.read_text(encoding="utf-8")))

    def test_the_mask_is_the_profile_s_others_affinity(self):
        for name in self.SCRIPTS:
            with self.subTest(script=name):
                text = (HERE / name).read_text(encoding="utf-8")
                found = re.search(r"-Pattern '(\^[^']*others_affinity[^']*)'", text)
                self.assertIsNotNone(found, "it does not read others_affinity")
                self.assertEqual("C02", re.search(found.group(1), 'others_affinity = "0xC02"').group(1))
                for as_the_keeper_reads_it in ('others_affinity="0XC02"', '  others_affinity  =  "C02"'):
                    self.assertEqual("C02", re.search(found.group(1), as_the_keeper_reads_it).group(1))
                self.assertIsNone(re.search(found.group(1), 'others_affinity = "{system}"'))
                self.assertIsNone(re.search(found.group(1), '# others_affinity = "0x3"'))


class ToneTriggerDefault(unittest.TestCase):
    """The default -Match of tone-trigger.ps1 (dasio#207): which log lines stop a service's trace."""

    @classmethod
    def setUpClass(cls):
        text = (HERE / "tone-trigger.ps1").read_text(encoding="utf-8")
        found = re.search(r"\[string\]\$Match = '([^']*)'", text)
        assert found, "no default -Match in tone-trigger.ps1"
        cls.rx = re.compile(found.group(1))

    def hit(self, line):
        return self.rx.search(line) is not None

    def test_the_breaks_and_loops_stop_it(self):
        for msg in (
            "a watched output broke like an ASIO host's missed buffer (dasio#207)",
            "a watched test tone broke: click = samples off the sine (dasio#207) watch=master channel=TONE L "
            'kind="click" at=16314957502 samples=1 db=-5.5 ago_ms=24',
            "a watched program output looped: the same samples came again lag=256 samples=252 ms=2.6 "
            "peak_dbfs=-12.0 grid=0",
        ):
            self.assertTrue(self.hit("WARN dasio " + msg), msg)

    def test_a_tone_break_of_lost_packets_does_not(self):
        # 26.12.2026: three of a night's five traces were the listening PC's own lost packets.
        for samples in (16, 48, 64, 100, 112, 119, 129, 247, 257, 503, 513, 1024, 1280):
            line = (f'WARN a watched test tone broke: click = samples off the sine (dasio#207) watch=master '
                    f'channel=TONE L kind="click" at=18884236992 samples={samples} db=-0.0 ago_ms=58')
            self.assertFalse(self.hit(line), samples)

    def test_a_tone_break_of_a_silent_block_stops_it(self):
        # A host that missed its buffer plays silence for one or more blocks (128 samples, 256, 512). The check counts
        # up to 8 fewer: near the sine's zero crossing silence is not off the sine.
        for samples in (120, 124, 128, 248, 249, 250, 256, 504, 509, 510, 512):
            line = (f'WARN a watched test tone broke: click = samples off the sine (dasio#207) watch=master '
                    f'channel=TONE L kind="click" at=18884236992 samples={samples} db=-0.0 ago_ms=58')
            self.assertTrue(self.hit(line), samples)

    def test_a_loop_the_hall_can_hear_stops_it(self):
        for peak in ("-45.0", "-30.2", "-6", "0.0"):
            line = (f"WARN a watched program output looped: the same samples came again (dasio#207) watch=master "
                    f"channels=FX R at=1 lag=64 samples=63 ms=0.7 peak_dbfs={peak} grid=23 ago_ms=29")
            self.assertTrue(self.hit(line), peak)

    def test_an_inaudible_loop_does_not(self):
        # mbc 29.11.2026 01:18:14Z: a 63-sample loop at -138.5 dBFS (two 24-bit LSBs) on a near-silent channel
        # saved FOH's ring and blinded the trigger for its 10-minute gap.
        for peak in ("-46.0", "-60.1", "-138.5"):
            line = (f"WARN a watched program output looped: the same samples came again (dasio#207) watch=master "
                    f"channels=FX R at=1 lag=64 samples=63 ms=0.7 peak_dbfs={peak} grid=23 ago_ms=29")
            self.assertFalse(self.hit(line), peak)

    def test_a_loud_step_stops_it(self):
        for peak in ("-45.0", "-45.3", "-30.2", "-9.9", "-0.0", "-12.5", "-30", "-45", "-5", "0.0", "0"):
            line = f"WARN a watched program output jumped: a step in the audio db=40.1 peak_dbfs={peak} grid=3"
            self.assertTrue(self.hit(line), peak)

    def test_a_quiet_step_does_not(self):
        for peak in ("-46.0", "-46", "-50.5", "-78.0", "-100.0", "-100", "-120.4"):
            line = f"WARN a watched program output jumped: a step in the audio db=40.1 peak_dbfs={peak} grid=3"
            self.assertFalse(self.hit(line), peak)

    def test_an_rx_stall_cut_does_not(self):
        line = ("WARN a watched output was cut while RX packets were missing or late from several sources: an RX "
                "stall, not an ASIO host's missed buffer (dasio#207)")
        self.assertFalse(self.hit(line))

    def test_a_tone_cut_by_the_reception_does_not(self):
        line = ("WARN a watched test tone was cut while packets of its flow came too late or not at all: the "
                "reception, not the watched host's sound (dasio#386)")
        self.assertFalse(self.hit(line))

    def test_the_summary_lines_do_not(self):
        self.assertFalse(self.hit("INFO a watched program output over the last 10 s jumps=3 worst_db=40.0"))
        self.assertFalse(self.hit("INFO a watched test tone over the last 10 s breaks=0"))


class EventTraceSave(unittest.TestCase):
    """Where event-trace.ps1 saves (dasio#207): never over an earlier run's trace."""

    @classmethod
    def setUpClass(cls):
        cls.text = (HERE / "event-trace.ps1").read_text(encoding="utf-8")

    def test_no_etl_default_means_a_stamped_utc_name(self):
        self.assertRegex(self.text, r"\[string\]\$Etl = ''")
        self.assertRegex(
            self.text,
            r"'C:\\ProgramData\\dasio\\tmp\\event-' \+ \(Get-Date\)\.ToUniversalTime\(\)\.ToString\('yyyyMMdd-HHmmss', \[Globalization\.CultureInfo\]::InvariantCulture\) \+ '\.etl'")
        self.assertNotIn("event.etl'", self.text)

    def test_the_save_never_overwrites_an_existing_file(self):
        self.assertRegex(self.text, r"\$p = \$ExecutionContext\.SessionState\.Path\.GetUnresolvedProviderPathFromPSPath\(\$p\)")
        self.assertRegex(self.text, r"if \(-not \(Test-Path -LiteralPath \$p\)\) \{ return \$p \}")
        self.assertRegex(self.text, r'\$c = \[IO\.Path\]::Combine\(\$d, "\$n-\$i\$x"\); if \(-not \(Test-Path -LiteralPath \$c\)\)')
        self.assertRegex(self.text, r"\$save = Free-Path \$save\s")
        # wpr is told the checked path, and the log names it.
        self.assertIn("Wpr @('-stop', $save,", self.text)
        self.assertIn('L "trace saved $save"', self.text)
        self.assertNotIn("'-stop', $Etl", self.text)


class ArmEventTrace(unittest.TestCase):
    """arm-event-trace.ps1 + trace-run.ps1 (dasio#207): the trigger and the ring re-arm by themselves."""

    @classmethod
    def setUpClass(cls):
        cls.arm = (HERE / "arm-event-trace.ps1").read_text(encoding="utf-8")
        cls.runner = (HERE / "trace-run.ps1").read_text(encoding="utf-8")
        cls.lib = (HERE / "trace-run-lib.ps1").read_text(encoding="utf-8")

    @staticmethod
    def declared(text):
        block = re.search(r"^param\((.*?)\)\n\$ErrorActionPreference", text, re.S | re.M)
        assert block, "no param block"
        body = re.sub(r"\[[^\]]*\]", "", block.group(1)).replace("$PSScriptRoot", "")
        return set(re.findall(r"\$([A-Za-z]+)", body))

    def test_the_installer_passes_only_what_the_runner_declares(self):
        declared = self.declared(self.runner)
        self.assertEqual({"Role", "To", "Match", "KeepSaves", "MinFreeGB", "GapMinutes", "PauseSeconds", "Dir"}, declared)
        line = re.search(r'\$arg = "([^\n]*)"', self.arm).group(1) + " " + re.search(r'\$arg \+= " ([^"]*)', self.arm).group(1)
        passed = set(re.findall(r"(?<![\w$])-([A-Za-z]+)", line.replace("-NoProfile -ExecutionPolicy Bypass -File", "")))
        self.assertEqual({"Role", "KeepSaves", "MinFreeGB", "GapMinutes", "To"}, passed)
        self.assertLessEqual(passed, declared)

    def test_a_site_hit_pattern_reaches_the_trigger_only_when_given(self):
        # mbc 28.11.2026 (dasio#207): CG content steps saved rings; the site narrows the pattern, the repo keeps none.
        self.assertIn('if ($Match) { $arg += " -Match `"$Match`"" }', self.arm)
        self.assertIn("if ($Match -and $Role -ne 'Trigger') { throw", self.arm)
        self.assertIn("if ($Match -match '\"') { throw", self.arm)
        self.assertIn("$sargs = @('-To', $To); if ($Match) { $sargs += @('-Match', $Match) }", self.runner)
        ring = re.search(r"\$sargs = @\('-KeepFlag'\)", self.runner)
        self.assertTrue(ring, "the ring passes only -KeepFlag")
        self.assertIn("if ($Match -match '\\\\$') { throw", self.arm)

    def test_a_site_pattern_takes_jumps_on_named_outputs_only(self):
        # The shape a site passes (its own channel names; generic here): the default's breaks, and a loud jump only
        # when one of the named outputs is in the channel list. `[^=]*` after the names would stop at `at=` (review).
        default = re.search(r"\[string\]\$Match = '([^']*)'", (HERE / "tone-trigger.ps1").read_text(encoding="utf-8")).group(1)
        breaks = default.split("|(output looped|output jumped)")[0]
        self.assertNotEqual(breaks, default, "the default's loud loop/step clause moved")
        site = breaks + r"|output jumped.*channels=[^=]*OUT 0[12].*peak_dbfs=(-([1-3]?[0-9]|4[0-5])|0)(\.|\b)"
        hit = "WARN x: a watched program output jumped (dasio#207) watch=master channels=OUT 01, FX L at=1 db=49.1 peak_dbfs=-38.1 grid=5"
        other = "WARN x: a watched program output jumped (dasio#207) watch=master channels=FX L, FX R at=1 db=46.0 peak_dbfs=-41.0 grid=37"
        quiet = "WARN x: a watched program output jumped (dasio#207) watch=master channels=OUT 01 at=1 db=20.0 peak_dbfs=-47.0 grid=5"
        broke = "WARN x: a watched output broke watch=master kind=\"zero\" channels=FX L"
        self.assertRegex(hit, site)
        self.assertNotRegex(other, site)
        self.assertNotRegex(quiet, site)
        self.assertRegex(broke, site)

    def test_the_installer_copies_what_the_runner_starts(self):
        listed = re.search(r"\$files = ([^\n]*)", self.arm).group(1)
        files = re.findall(r"'([^']+)'", listed)
        self.assertEqual(["trace-run.ps1", "trace-run-lib.ps1", "event-trace.ps1", "tone-trigger.ps1"], files)
        for name in files + ["dasio-csw.wprp"]:
            self.assertTrue((HERE / name).is_file(), name)
        self.assertIn("'event-trace.ps1'", self.runner)
        self.assertIn("'tone-trigger.ps1'", self.runner)
        self.assertIn("'dasio-csw.wprp'", self.arm)

    def test_the_task_is_a_boot_task_that_never_runs_twice(self):
        self.assertIn("New-ScheduledTaskTrigger -AtStartup", self.arm)
        self.assertRegex(self.arm, r"New-ScheduledTaskTrigger -Once -At \(Get-Date\) -RepetitionInterval")
        self.assertIn("-MultipleInstances IgnoreNew", self.arm)
        self.assertIn("-ExecutionTimeLimit ([TimeSpan]::Zero)", self.arm)
        self.assertRegex(self.arm, r"-UserId 'SYSTEM'.*-RunLevel Highest")
        self.assertIn("-Force", self.arm)  # a second install replaces the task

    def test_the_trigger_needs_the_daw_pc_as_a_parameter_and_no_address_is_in_the_repo(self):
        for text in (self.arm, self.runner):
            self.assertRegex(text, r"\$Role -eq 'Trigger' -and .*-not \$To")
            self.assertNotRegex(text, r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b")

    def test_the_guards_refuse_and_never_delete(self):
        self.assertIn("event-trace.stop", self.lib)
        self.assertRegex(self.lib, r"\$n -ge \$KeepSaves")
        self.assertRegex(self.lib, r"\$free -lt \$MinFreeGB")
        self.assertIn("event-*.etl", self.lib)
        # the stop flag pauses without being removed here: event-trace.ps1 removes it only at its own start,
        # which the refusal precedes.
        self.assertNotRegex(self.runner + self.lib, r"Remove-Item")
        self.assertNotRegex(self.runner + self.lib, r"\.etl'?\)?\s*\|\s*Remove")
        self.assertRegex(self.runner, r"(?s)\$why = Get-Refusal[^\n]*\s+if \(\$why\) \{.*?continue\s*\}")

    def test_a_hit_waits_the_gap_and_every_child_is_followed_by_a_pause(self):
        self.assertRegex(self.runner, r"if \(\$hit\) \{[^}]*Start-Sleep -Seconds \(\$GapMinutes \* 60\) \}")
        self.assertIn("Start-Sleep -Seconds $PauseSeconds", self.runner)
        # the hit patterns match what the scripts write
        ring = (HERE / "event-trace.ps1").read_text(encoding="utf-8")
        self.assertIn('L "trace saved $save"', ring)
        self.assertIn("'^\\S+ trace saved '", self.runner)
        self.assertRegex(self.runner, r"\$hitRx = '\^hit '")
        self.assertIn('"hit $((Get-Date)', (HERE / "tone-trigger.ps1").read_text(encoding="utf-8"))


class PowerShellHygiene(unittest.TestCase):
    """What PowerShell 5.1 refuses or silently does otherwise, found by reading (CI also parses every script, dasio#207)."""

    ALIASES = {"kill", "ps", "sleep", "sort", "select", "where", "echo", "cat", "ls", "dir", "cd", "rm", "cp", "mv", "man",
               "write", "type", "copy", "move", "del", "diff", "gc", "gl", "gm", "gp", "gs", "gu", "h", "history", "icm",
               "iex", "ii", "measure", "md", "ni", "oh", "r", "ren", "rd", "sc", "start", "sv", "tee", "wget", "curl"}

    @staticmethod
    def scripts():
        root = HERE.parents[1]
        return sorted(p for p in root.rglob("*.ps1") if not {"target", ".git", "node_modules"} & set(p.relative_to(root).parts))

    def test_every_ps1_of_the_repo_is_read(self):
        names = {p.relative_to(HERE.parents[1]).as_posix() for p in self.scripts()}
        self.assertGreater(len(names), 15)
        self.assertIn("drivers/ndis-pacer/scripts/install.ps1", names)
        self.assertIn("scripts/trace/trace-run.ps1", names)

    def test_no_string_has_a_variable_followed_by_a_colon(self):
        # "$name: x" reads $name: as a scope or drive reference, a parse error (arm-event-trace.ps1, 28.11.2026).
        bad = re.compile(r'"[^"\n]*\$(?!env:|script:|global:|local:|private:|using:)[A-Za-z_]\w*:(?=[\s"])')
        for path in self.scripts():
            for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                if line.lstrip().startswith("#"):
                    continue
                self.assertIsNone(bad.search(line), f"{path.name}:{number}: {line.strip()}")

    @staticmethod
    def script_param_block(text):
        """The script's own param(...) body: the first statement after comments and attributes, matched by parenthesis
        depth (quotes respected, # comments dropped), or None."""
        lines = [l for l in text.splitlines()]
        i = 0
        while i < len(lines) and (not lines[i].strip() or lines[i].lstrip().startswith("#") or lines[i].lstrip().startswith("[")):
            if lines[i].lstrip().startswith("<#"):
                while i < len(lines) and "#>" not in lines[i]:
                    i += 1
            i += 1
        rest = "\n".join(lines[i:])
        m = re.match(r"(?i)\s*param\s*\(", rest)
        if not m:
            return None
        depth, out, q, j = 1, [], None, m.end()
        while j < len(rest) and depth:
            c = rest[j]
            if q:
                if c == q:
                    q = None
            elif c in "'\"":
                q = c
            elif c == "#":
                nl = rest.find("\n", j)
                j = len(rest) if nl < 0 else nl
                continue
            elif c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
                if not depth:
                    break
            out.append(c)
            j += 1
        return "".join(out)

    def test_script_param_block_reader(self):
        f = self.script_param_block
        self.assertEqual(f("# c\n[CmdletBinding()]\nparam([string]$A = (Join-Path 'x' 'y'),\n[string]$B = $PSScriptRoot)\n$x"),
                         "[string]$A = (Join-Path 'x' 'y'),\n[string]$B = $PSScriptRoot")
        self.assertNotIn("PSScriptRoot", f("param([string]$A = 'x' # $PSScriptRoot is not used here\n)\n"))
        self.assertIsNone(f("$x = 1\nfunction F { param($PSScriptRoot) }"))
        self.assertEqual(f("param([ValidateSet('a', ')')][string]$R)\n"), "[ValidateSet('a', ')')][string]$R")

    def test_no_param_default_reads_an_automatic_path(self):
        # In an advanced script ([Parameter()], [CmdletBinding()]) Windows PowerShell 5.1 leaves $PSScriptRoot (and
        # $PSCommandPath, $MyInvocation's path) empty in a param() default: trace-run.ps1's -Dir was '' under its task and
        # Join-Path refused it (FOH, 28.11.2026). Default to '' and set it in the body.
        for path in self.scripts():
            block = self.script_param_block(path.read_text(encoding="utf-8"))
            if block is None:
                continue
            for name in ("$PSScriptRoot", "$PSCommandPath", "$MyInvocation"):
                self.assertNotIn(name, block, f"{path.name}: {name} in a param() default")

    def test_no_function_is_shadowed_by_a_builtin_alias(self):
        for path in self.scripts():
            for name in re.findall(r"(?im)^\s*function\s+([\w-]+)", path.read_text(encoding="utf-8")):
                self.assertNotIn(name.lower(), self.ALIASES, f"{path.name}: function {name}")


class ArmEventTraceReview(unittest.TestCase):
    """The review of the first arm-event-trace.ps1 / trace-run.ps1 (dasio#207): what each fix has to show."""

    @classmethod
    def setUpClass(cls):
        read = lambda n: (HERE / n).read_text(encoding="utf-8")  # noqa: E731
        cls.arm, cls.runner, cls.ring, cls.trig, cls.lib = (read(n) for n in
            ("arm-event-trace.ps1", "trace-run.ps1", "event-trace.ps1", "tone-trigger.ps1", "trace-run-lib.ps1"))

    def test_the_pure_decisions_live_in_a_library_the_runner_dot_sources(self):
        self.assertRegex(self.runner, r"\. \(Join-Path \$PSScriptRoot 'trace-run-lib\.ps1'\)")
        for fn in ("Get-RunLines", "Test-Hit", "Get-Refusal"):
            self.assertIn(f"function {fn}", self.lib)
            self.assertNotIn(f"function {fn}", self.runner)
        self.assertNotRegex(self.lib, r"(?m)^\s*while \(")  # no loop: dot-sourcing it must return
        self.assertIn("'trace-run-lib.ps1'", self.arm.split("$files = ")[1].split("\n")[0])
        self.assertTrue((HERE / "test-trace-run-lib.ps1").is_file())

    def test_the_stop_flag_is_tested_again_right_after_the_wpr_cancel(self):
        after = self.runner.split("wpr.exe -cancel")[1]
        self.assertRegex(after, r"(?s)^.*?\$why = Get-Refusal.*?continue.*?L \"start \$script\"")

    def test_a_hit_sleeps_the_gap_only_and_a_failed_start_the_pause(self):
        self.assertRegex(self.runner, r"if \(\$hit\) \{[^}]*Start-Sleep -Seconds \(\$GapMinutes \* 60\) \}\s*"
                         r"elseif \(\$ran\.TotalSeconds -ge 60\) \{[^}]*\} else \{ Start-Sleep -Seconds \$PauseSeconds \}")

    def test_remove_always_takes_back_the_flag_it_made_and_logs_the_force_after_the_kill(self):
        a = self.arm
        self.assertRegex(a, r"(?s)\$madeFlag = \$false.*?try \{.*?\} finally \{[^}]*if \(\$madeFlag\) \{ Remove-Item")
        self.assertLess(a.index("Stop-TraceProc $runners; Stop-TraceProc $kids"), a.index("ended by force"))

    def test_remove_ends_this_roles_runner_and_its_children_only(self):
        self.assertIn("function Stop-TraceProc", self.arm)
        self.assertRegex(self.arm, r"trace-run\\\.ps1\.\* -Role \$Role")
        self.assertIn("ParentProcessId", self.arm)
        self.assertRegex(self.arm, r"arm-event-trace\\\.ps1")
        self.assertRegex(self.arm, r"\$_\.ProcessId -ne \$PID")

    def test_remove_of_a_ring_pauses_first_waits_then_stops_the_task_then_cancels_wpr(self):
        a = self.arm
        order = [a.index(x) for x in ("$madeFlag", "Wait-RingEnd", "Stop-ScheduledTask", "Unregister-ScheduledTask", "wpr.exe -cancel")]
        self.assertEqual(order, sorted(order))
        # only a flag this run made is taken away again
        self.assertRegex(a, r"if \(\$madeFlag\) \{ Remove-Item")
        self.assertRegex(a, r"\$madeFlag = -not \(Test-Path -LiteralPath \$flag\)")

    def test_a_flag_made_after_the_runners_check_is_kept(self):
        self.assertIn("[switch]$KeepFlag", self.ring)
        self.assertRegex(self.ring, r"if \(\$KeepFlag -and \(Test-Path \$Flag\)\) \{ L '[^']*'; return \}")
        self.assertRegex(self.runner, r"event-trace\.ps1.*-KeepFlag|\$sargs = @\('-KeepFlag'\)")

    def test_a_stale_wpr_session_is_cancelled_before_a_ring_start_and_a_failure_is_logged(self):
        self.assertRegex(self.runner, r"wpr\.exe -cancel")
        self.assertRegex(self.runner, r"FAILED\|[^'\n]*failed")

    def test_a_hit_is_only_read_from_what_this_child_wrote(self):
        self.assertIn("function Test-Hit", self.lib)
        self.assertIn("LastWriteTimeUtc", self.lib)
        self.assertRegex(self.lib, r"'\^start '")

    def test_the_ring_opens_its_udp_port_in_the_firewall(self):
        self.assertIn("New-NetFirewallRule", self.arm)
        self.assertRegex(self.arm, r"-Protocol UDP -LocalPort \$Port")
        self.assertRegex(self.arm, r"Remove-NetFirewallRule")
        self.assertRegex(self.ring, r"\[int\]\$Port = %s\)" % re.search(r"\$Port = (\d+)", self.arm).group(1))

    def test_the_trigger_resolves_its_target_at_start(self):
        self.assertRegex(self.trig, r"GetHostAddresses\(\$To\)")
        self.assertIn("cannot resolve", self.trig)
        resolve = self.trig.index("GetHostAddresses")
        self.assertLess(resolve, self.trig.index("while ("))


class TruncatedAndShuffled(Temp):
    def test_last_row_without_its_newline_is_skipped_even_when_it_parses(self):
        # an S row with all its fields, but cut inside the address: it parses, with a wrong address
        base = fixture_text()
        path = self.cut_file(base + "S,455000,8,1000,FFFFF800")
        cut = cutlib.load(path)
        self.assertEqual(cut.skipped, 1)
        self.assertNotIn(0xFFFFF800, [r[3] for r in cut.sm])
        self.assertEqual(len(cut.sm), len(cutlib.load(CUT).sm))
        _, out = run(csw_res, path, "--proc", "daw.exe")
        self.assertIn("1 malformed rows skipped", out)

    def test_a_cut_with_its_final_newline_counts_nothing(self):
        self.assertEqual(cutlib.load(CUT).skipped, 0)

    def test_malformed_row_outside_the_window_is_counted(self):
        path = self.cut_file(fixture_text() + "C,990000,x,y\n")
        _, out = run(csw_dump, path, "44", "55", "--proc", "daw.exe", "--cpus", "8-9")
        self.assertIn("1 malformed rows skipped", out)
        self.assertEqual(cutlib.load(path, window=(44, 55)).skipped, 1)

    def test_rows_in_any_order_read_like_rows_in_time_order(self):
        lines = fixture_text().splitlines()
        timed = [i for i, l in enumerate(lines) if l[0] in "CRSID"]
        rows = [lines[i] for i in timed]
        random.Random(207).shuffle(rows)
        for i, r in zip(timed, rows):
            lines[i] = r
        self.assertNotEqual(lines, fixture_text().splitlines())
        shuffled = self.cut_file("\n".join(lines) + "\n")
        for args in (["--tid", "1000"], []):
            _, ordered = run(csw_an, CUT, "--proc", "daw.exe", *args)
            _, mixed = run(csw_an, shuffled, "--proc", "daw.exe", *args)
            self.assertEqual(ordered, mixed)
        self.assertIn("0.0 .. 99.4 ms", mixed)


if __name__ == "__main__":
    unittest.main()
