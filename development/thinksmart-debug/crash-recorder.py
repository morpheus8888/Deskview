#!/usr/bin/python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Keep a small, independently synced kernel and resource trace on Linux."""

import argparse
import errno
import json
import os
from pathlib import Path
import select
import signal
import sys
import time


SEGMENT_SIZE = 2 * 1024 * 1024
SEGMENTS = 3
SYNC_SECONDS = 1
SAMPLE_SECONDS = 30


def read_text(path):
    try:
        return Path(path).read_text().strip()
    except (OSError, UnicodeError):
        return None


class Recorder:
    def __init__(self, directory, boot_id, segment_size=SEGMENT_SIZE):
        self.directory = directory
        self.boot_id = boot_id
        self.segment_size = segment_size
        self.dirty = False
        self.file = self.open_segment()

    def segment(self, index):
        name = "trace.jsonl" if index == 0 else f"trace.jsonl.{index}"
        return self.directory / name

    def open_segment(self):
        path = self.segment(0)
        existing = path.exists()
        stream = path.open("a+b", buffering=0)
        if stream.tell():
            # Separate a partial record left by loss of power from the next record.
            stream.seek(-1, os.SEEK_END)
            if stream.read(1) != b"\n":
                stream.write(b"\n")
                self.dirty = True
        if not existing:
            directory_fd = os.open(self.directory, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(directory_fd)
            finally:
                os.close(directory_fd)
        return stream

    def append(self, event, **fields):
        data = {
            "boot_id": self.boot_id,
            "boottime_ms": int(time.clock_gettime(time.CLOCK_BOOTTIME) * 1000),
            "realtime": time.time(),
            "event": event,
            **fields,
        }
        line = (json.dumps(data, separators=(",", ":")) + "\n").encode()
        if self.file.tell() and self.file.tell() + len(line) > self.segment_size:
            self.sync()
            self.file.close()
            for index in reversed(range(1, SEGMENTS)):
                source = self.segment(index - 1)
                if source.exists():
                    source.replace(self.segment(index))
            self.file = self.open_segment()
        self.dirty = True
        view = memoryview(line)
        while view:
            view = view[self.file.write(view):]

    def sync(self):
        if self.dirty:
            os.fdatasync(self.file.fileno())
            self.dirty = False

    def close(self):
        try:
            self.sync()
        finally:
            self.file.close()


def sample():
    meminfo = read_text("/proc/meminfo") or ""
    memory = {
        key: value.strip()
        for key, _, value in (line.partition(":") for line in meminfo.splitlines())
        if key in {"MemAvailable", "SwapFree", "CmaFree"}
    }
    temperatures = {}
    for zone in Path("/sys/class/thermal").glob("thermal_zone*"):
        name = read_text(zone / "type")
        millidegrees = read_text(zone / "temp")
        if name and millidegrees:
            try:
                temperatures[f"{zone.name}:{name}"] = int(millidegrees) / 1000
            except ValueError:
                continue
    disk = os.statvfs("/")
    return {
        "memory": memory,
        "pressure": {kind: read_text(f"/proc/pressure/{kind}") for kind in ("cpu", "memory", "io")},
        "temperature_c": temperatures,
        "disk_available_bytes": disk.f_bavail * disk.f_frsize,
    }


def record_kernel(fd, recorder):
    for _ in range(256):
        try:
            line = os.read(fd, 64 * 1024)
        except BlockingIOError:
            return
        except BrokenPipeError:
            recorder.append("kernel_records_lost")
            continue
        if not line:
            raise OSError(errno.EIO, "kernel record stream ended")
        recorder.append("kernel", record=line.decode(errors="replace").rstrip("\n"))


def monitor(recorder, source, running):
    try:
        fd = os.open(source, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC)
    except OSError as error:
        fd = None
        recorder.append("kernel_unavailable", errno=error.errno)
        print(f"Kernel capture unavailable (errno {error.errno}); resource sampling continues", flush=True)

    try:
        recorder.append(
            "recorder_started",
            kernel_release=os.uname().release,
            kernel_available=fd is not None,
            ramoops_device=any(Path("/sys/bus/platform/devices").glob("*ramoops*")),
        )
        recorder.sync()
        next_sample = time.monotonic()
        next_sync = next_sample + SYNC_SECONDS
        poller = select.poll()
        if fd is not None:
            poller.register(fd, select.POLLIN)
        while running():
            now = time.monotonic()
            if now >= next_sample:
                recorder.append("resources", **sample())
                next_sample = now + SAMPLE_SECONDS
            if now >= next_sync:
                recorder.sync()
                next_sync = now + SYNC_SECONDS
            delay = min(next_sample, next_sync) - time.monotonic()
            if poller.poll(max(0, int(delay * 1000))) and fd is not None:
                try:
                    record_kernel(fd, recorder)
                except OSError as error:
                    recorder.append("kernel_unavailable", errno=error.errno)
                    print(f"Kernel capture stopped (errno {error.errno}); resource sampling continues", flush=True)
                    poller.unregister(fd)
                    os.close(fd)
                    fd = None
        recorder.append("recorder_stopped")
    finally:
        if fd is not None:
            os.close(fd)
        recorder.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--directory", type=Path, required=True, help="existing private state directory")
    args = parser.parse_args()
    boot_id = read_text("/proc/sys/kernel/random/boot_id")
    if not boot_id:
        sys.exit("Cannot determine Linux boot ID")
    running = True

    def stop(_signum, _frame):
        nonlocal running
        running = False

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    monitor(Recorder(args.directory, boot_id), "/dev/kmsg", lambda: running)


if __name__ == "__main__":
    main()
