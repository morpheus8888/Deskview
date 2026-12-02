"""Offline socket and class-contract checks; importing never loads live config."""
import multiprocessing
import socket
import struct
import tempfile
import time
import unittest
from pathlib import Path
import vision_guard

class FakeDetector:
    def detect(self, jpeg):
        if jpeg != b"test JPEG":
            raise ValueError("bad image")
        return "C", 0.8

class VisionTests(unittest.TestCase):
    def test_classes(self):
        for c in (8, 15):
            self.assertTrue(vision_guard.accepted(c, .25))
            self.assertFalse(vision_guard.accepted(c, .249))
        for c in (0, 7, 9, 14):
            self.assertFalse(vision_guard.accepted(c, .99))

    def test_local_socket_and_recovery(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'guard.sock'
            process = multiprocessing.Process(target=vision_guard.serve, args=(FakeDetector(), path))
            process.start()
            try:
                deadline = time.monotonic() + 3
                while not path.exists() and time.monotonic() < deadline:
                    time.sleep(.01)
                self.assertEqual(path.stat().st_mode & 0o777, 0o600)
                for payload, expected in [(b"bad", b"E 0\n"), (b"test JPEG", b"C 0.8000\n")]:
                    with socket.socket(socket.AF_UNIX) as connection:
                        connection.settimeout(2)
                        connection.connect(str(path))
                        connection.sendall(struct.pack('!I', len(payload)) + payload)
                        self.assertEqual(connection.recv(100), expected)
                with socket.socket(socket.AF_UNIX) as connection:
                    connection.connect(str(path))
                    connection.sendall(struct.pack('!I', vision_guard.MAX_IMAGE + 1))
                    self.assertEqual(connection.recv(100), b"E 0\n")
            finally:
                process.terminate(); process.join(3)

if __name__ == '__main__':
    unittest.main()
