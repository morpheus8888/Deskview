# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera

import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch


spec = importlib.util.spec_from_file_location("crash_recorder", Path(__file__).with_name("crash-recorder.py"))
crash = importlib.util.module_from_spec(spec)
spec.loader.exec_module(crash)


class RecorderTest(unittest.TestCase):
    def test_rotation_is_bounded_and_preserves_records_across_boots(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for boot in ("synthetic-a", "synthetic-b"):
                trace = crash.Recorder(root, boot, segment_size=1024)
                for value in range(7):
                    trace.append("probe", value=value)
                trace.close()
            segments = sorted(root.iterdir(), reverse=True)
            self.assertLessEqual(len(segments), crash.SEGMENTS)
            self.assertTrue(all(path.stat().st_size <= 1024 for path in segments))
            rows = [json.loads(line) for path in segments for line in path.read_text().splitlines()]
            self.assertEqual({row["boot_id"] for row in rows}, {"synthetic-a", "synthetic-b"})
            self.assertEqual(rows[-1]["value"], 6)
            self.assertEqual(rows[-1]["boot_id"], "synthetic-b")

    def test_restart_keeps_new_records_readable_after_torn_line(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "trace.jsonl").write_bytes(b'{"boot_id":')
            trace = crash.Recorder(root, "restart")
            trace.append("probe")
            trace.close()
            self.assertEqual(json.loads((root / "trace.jsonl").read_text().splitlines()[-1])["event"], "probe")

    def test_kernel_records_and_missing_source_are_explicit(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            reader, writer = os.pipe2(os.O_NONBLOCK | os.O_CLOEXEC)
            try:
                trace = crash.Recorder(root, "capture")
                os.write(writer, b"4,91,123,-;synthetic kernel line\n")
                crash.record_kernel(reader, trace)
                trace.close()
            finally:
                os.close(writer)
                os.close(reader)
            trace = crash.Recorder(root, "missing")
            with patch("builtins.print"):
                crash.monitor(trace, root / "missing-kmsg", lambda: False)
            rows = [json.loads(line) for line in (root / "trace.jsonl").read_text().splitlines()]
            self.assertEqual(rows[0]["record"], "4,91,123,-;synthetic kernel line")
            self.assertEqual([row["event"] for row in rows[1:]],
                             ["kernel_unavailable", "recorder_started", "recorder_stopped"])
            self.assertFalse(rows[2]["kernel_available"])


if __name__ == "__main__":
    unittest.main()
