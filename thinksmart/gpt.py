# SPDX-License-Identifier: GPL-3.0-or-later
"""Strict Lenovo GPT validation and per-device stage-B transformation.

The layout algorithm follows jethac/lenovo-thinksmart-view streams/stage-b.
No UUID or calibration from another device is ever used.
"""
from dataclasses import dataclass, replace
from pathlib import Path
import struct
import uuid
import zlib

SECTOR = 512
TOTAL = 15269888
DISK_BYTES = TOTAL * SECTOR
HEADER = struct.Struct('<8sIIIIQQQQ16sQIII')
ENTRY = struct.Struct('<16s16sQQQ72s')
TAIL = ('persist', 'syscfg', 'mcfg', 'apdp', 'msadp')


@dataclass(frozen=True)
class Partition:
    number: int
    name: str
    start: int
    size: int
    type: bytes
    guid: bytes
    attrs: int


@dataclass(frozen=True)
class Table:
    fields: tuple
    entries: tuple
    pmbr: bytes

    def by_name(self, name):
        return next(p for p in self.entries if p.name == name)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def parse(primary, backup):
    require(len(primary) == 34 * SECTOR and len(backup) == 33 * SECTOR,
            'GPT incompleta: dimensioni inattese')
    require(primary[510:512] == b'\x55\xaa' and primary[450] == 0xee,
            'MBR protettivo non valido')
    headers = []
    arrays = []
    for data, area, my, alt, entry_lba in (
        (primary[512:1024], primary[1024:], 1, TOTAL - 1, 2),
        (backup[-512:], backup[:-512], TOTAL - 1, 1, TOTAL - 33),
    ):
        f = list(HEADER.unpack(data[:HEADER.size]))
        require(f[0] == b'EFI PART' and f[1] == 0x10000 and f[2] == HEADER.size
                and f[4] == 0, 'Header GPT non riconosciuto')
        expected = f[3]
        f[3] = 0
        require(zlib.crc32(HEADER.pack(*f)) & 0xffffffff == expected,
                'CRC header GPT errato')
        f[3] = expected
        require((f[5], f[6], f[7], f[8], f[10], f[11], f[12]) ==
                (my, alt, 34, TOTAL - 34, entry_lba, 52, 128),
                'Geometria GPT non supportata')
        used = f[11] * f[12]
        require(zlib.crc32(area[:used]) & 0xffffffff == f[13],
                'CRC partizioni GPT errato')
        require(not any(area[used:]), 'Area GPT inutilizzata non vuota')
        headers.append(f)
        arrays.append(area)
    require(headers[0][9] == headers[1][9] and arrays[0] == arrays[1],
            'Le due copie GPT non coincidono: serve recupero, non una nuova installazione')
    parts = []
    for i in range(52):
        raw = arrays[0][i * 128:(i + 1) * 128]
        typ, guid, start, end, attrs, name = ENTRY.unpack(raw)
        if typ == bytes(16):
            require(not any(raw), 'Partizione vuota con dati residui')
            continue
        name = name.decode('utf-16le').rstrip('\0')
        require(name and '\0' not in name and 34 <= start <= end <= TOTAL - 34,
                'Partizione GPT fuori limiti')
        parts.append(Partition(i + 1, name, start, end - start + 1, typ, guid, attrs))
    require(len({p.name for p in parts}) == len(parts), 'Nomi partizione duplicati')
    ordered = sorted(parts, key=lambda p: p.start)
    require(all(a.start + a.size <= b.start for a, b in zip(ordered, ordered[1:])),
            'Partizioni sovrapposte')
    return Table(tuple(headers[0]), tuple(parts), primary[:512])


def validate_stock(table, layout_file):
    expected = []
    for line in Path(layout_file).read_text().splitlines():
        if not line.strip() or line.startswith('#'):
            continue
        n, name, start, size, typ, attrs = line.split()
        size = TOTAL - 34 - int(start) + 1 if size == 'REST' else int(size)
        expected.append((int(n), name, int(start), size,
                         uuid.UUID(typ).bytes_le, int(attrs, 16)))
    actual = [(p.number, p.name, p.start, p.size, p.type, p.attrs) for p in table.entries]
    require(actual == expected, 'Layout diverso da Android originale CD-18781Y: conversione rifiutata')


def transformed(table):
    end = (TOTAL - 33) // 2048 * 2048
    slots = [(name, ((table.by_name(name).size + 2047) // 2048) * 2048) for name in TAIL]
    pos = end - sum(size for _, size in slots)
    kept = [p for p in table.entries if p.number <= 23]
    system = table.by_name('system')
    kept.append(replace(system, size=pos - system.start))
    for number, (name, slot) in enumerate(slots, 25):
        kept.append(replace(table.by_name(name), number=number, start=pos))
        pos += slot
    return Table(table.fields, tuple(kept), table.pmbr)


def encode(table):
    area = bytearray(32 * SECTOR)
    for p in table.entries:
        raw = ENTRY.pack(p.type, p.guid, p.start, p.start + p.size - 1,
                         p.attrs, p.name.encode('utf-16le').ljust(72, b'\0'))
        area[(p.number - 1) * 128:p.number * 128] = raw
    f = list(table.fields)
    f[13] = zlib.crc32(area[:52 * 128]) & 0xffffffff

    def header(my, alt, entries):
        h = list(f)
        h[3] = 0
        h[5], h[6], h[10] = my, alt, entries
        h[3] = zlib.crc32(HEADER.pack(*h)) & 0xffffffff
        return HEADER.pack(*h).ljust(SECTOR, b'\0')

    return (table.pmbr + header(1, TOTAL - 1, 2) + area,
            bytes(area) + header(TOTAL - 1, 1, TOTAL - 33))


def from_disk(path):
    with Path(path).open('rb') as f:
        primary = f.read(34 * SECTOR)
        f.seek((TOTAL - 33) * SECTOR)
        backup = f.read(33 * SECTOR)
    return parse(primary, backup)
