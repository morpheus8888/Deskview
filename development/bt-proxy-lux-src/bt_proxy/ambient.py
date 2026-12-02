# SPDX-License-Identifier: MIT
"""VCNL4200 ambient light only: share ALS reads without enabling proximity IR."""
from __future__ import annotations
import ctypes
import fcntl
from pathlib import Path

class _Data(ctypes.Union):
    _fields_ = [("word", ctypes.c_uint16), ("block", ctypes.c_uint8 * 34)]
class _Args(ctypes.Structure):
    _fields_ = [("read_write", ctypes.c_uint8), ("command", ctypes.c_uint8),
                ("size", ctypes.c_uint32), ("data", ctypes.POINTER(_Data))]
_libc = ctypes.CDLL(None, use_errno=True)
_libc.ioctl.argtypes = [ctypes.c_int, ctypes.c_ulong, ctypes.c_void_p]
_libc.ioctl.restype = ctypes.c_int

def _word(fd: int, register: int, value: int | None = None) -> int:
    data = _Data()
    if value is not None: data.word = value
    args = _Args(value is None, register, 3, ctypes.pointer(data))
    if _libc.ioctl(fd, 0x0720, ctypes.byref(args)) < 0:
        raise OSError(ctypes.get_errno(), "ALS SMBus transaction failed")
    return data.word

def find_bus(root: Path = Path("/sys/bus/iio/devices")) -> Path | None:
    for device in sorted(root.glob("iio:device*")):
        try:
            if (device / "name").read_text().strip() != "vcnl4000": continue
            bus = device.resolve().parent.parent.name
            if bus.startswith("i2c-"): return Path("/dev") / bus
        except OSError: continue
    return None

def read_lux() -> float | None:
    bus = find_bus()
    if bus is None: return None
    try:
        with bus.open("r+b", buffering=0) as stream:
            fd = stream.fileno()
            fcntl.ioctl(fd, 0x0706, 0x51)
            conf = _word(fd, 0x00)
            if conf & 1:
                _word(fd, 0x00, conf & ~1)
                return None  # Allow the integration period before the next read.
            raw = _word(fd, 0x09)
            return raw * 0.024 / (1 << ((conf >> 6) & 3))
    except OSError:
        return None
