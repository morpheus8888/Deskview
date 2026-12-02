# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Measure one hardware RTSP decode session without changing any running UI service."""
import argparse
import array
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import time

parser = argparse.ArgumentParser()
parser.add_argument('--helper', required=True)
parser.add_argument('--url-file', required=True)
parser.add_argument('--seconds', type=float, default=10)
args = parser.parse_args()
url = Path(args.url_file).read_text().strip()
frames = 0
memory_types = set()
layouts = set()
clock_ticks = os.sysconf('SC_CLK_TCK')
with tempfile.TemporaryDirectory(prefix='camera-probe-') as directory:
    path = str(Path(directory) / 'video.sock')
    child = subprocess.Popen([args.helper, path, '120'], stdin=subprocess.PIPE,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                             env={**os.environ, 'GST_DEBUG': '0'})
    child.stdin.write((url + '\n').encode())
    child.stdin.close()
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    client.settimeout(2)
    started = time.monotonic()
    try:
        while True:
            try:
                client.connect(path)
                break
            except OSError:
                if child.poll() is not None or time.monotonic() - started > 6:
                    raise RuntimeError('camera helper did not start')
                time.sleep(.05)
        first = None
        while time.monotonic() - started < args.seconds:
            try:
                header, ancillary, _, _ = client.recvmsg(8, socket.CMSG_SPACE(16 * 4))
            except socket.timeout:
                continue
            if not header:
                raise RuntimeError('camera helper closed the video socket')
            fds = array.array('i')
            for level, kind, data in ancillary:
                if level == socket.SOL_SOCKET and kind == socket.SCM_RIGHTS:
                    fds.frombytes(data[:len(data) - len(data) % fds.itemsize])
            try:
                while len(header) < 8:
                    more = client.recv(8 - len(header))
                    if not more: raise RuntimeError('short header')
                    header += more
                kind, size = struct.unpack('<II', header)
                if size > 1 << 20: raise RuntimeError('oversized frame metadata')
                body = bytearray()
                while len(body) < size:
                    more = client.recv(size - len(body))
                    if not more: raise RuntimeError('short payload')
                    body.extend(more)
                if kind == 0:
                    frames += 1
                    first = first or time.monotonic()
                    memory_types.add(body[52])
                    n_memory = body[53]
                    n_meta = struct.unpack_from('<H', body, 54)[0]
                    offset = 56 + 16 * n_memory
                    for _ in range(n_meta):
                        total, length = struct.unpack_from('<II', body, offset)
                        name = body[offset + 8:offset + 8 + length]
                        if name == b'GstVideoMeta':
                            meta = offset + 8 + length + 2
                            fmt, width, height = struct.unpack_from('<iii', body, meta + 4)
                            layouts.add((fmt, width, height))
                        offset += total
                    client.sendall(struct.pack('<IIQ', 1, 8, struct.unpack_from('<Q', body)[0]))
            finally:
                for fd in fds: os.close(fd)
        elapsed = time.monotonic() - started
        stat = Path(f'/proc/{child.pid}/stat').read_text().split()
        cpu = (int(stat[13]) + int(stat[14])) / clock_ticks
        pages = int(Path(f'/proc/{child.pid}/statm').read_text().split()[1])
        print(json.dumps({'frames': frames, 'elapsed_s': round(elapsed, 2),
                          'startup_s': round(first - started, 2) if first else None,
                          'cpu_one_core_pct': round(cpu / elapsed * 100, 2),
                          'rss_mib': round(pages * os.sysconf('SC_PAGE_SIZE') / 1048576, 2),
                          'memory_types': sorted(memory_types), 'video_layouts': sorted(layouts),
                          'hardware_only_pipeline': True}))
        if not frames or memory_types != {1} or not layouts or any(x[0] != 23 for x in layouts):
            raise RuntimeError('no usable NV12 dma-buf frames were observed')
    finally:
        client.close()
        child.terminate()
        try: child.wait(timeout=2)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
