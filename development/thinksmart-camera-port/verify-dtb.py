# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Refuse a camera DTB that changes unrelated properties of the installed tree."""
from pathlib import Path
import struct

def tree(path):
    raw = Path(path).read_bytes()
    hdr = struct.unpack_from('>10I', raw)
    assert hdr[0] == 0xd00dfeed and hdr[1] == len(raw)
    strings = raw[hdr[3]:hdr[3] + hdr[8]]
    offset = hdr[2]
    stack, result = [], {}
    while True:
        token, = struct.unpack_from('>I', raw, offset)
        offset += 4
        if token == 1:
            end = raw.index(0, offset)
            stack.append(raw[offset:end].decode())
            offset = (end + 4) & ~3
        elif token == 2:
            stack.pop()
        elif token == 3:
            length, name_off = struct.unpack_from('>II', raw, offset)
            offset += 8
            name = strings[name_off:strings.index(0, name_off)].decode()
            result['/'.join(stack) + '/' + name] = raw[offset:offset + length]
            offset = (offset + length + 3) & ~3
        elif token == 4:
            continue
        elif token == 9:
            return result
        else:
            raise ValueError(token)

base = Path(__file__).resolve().parent
before = tree(base / 'original.dtb')
after = tree(base / 'camera.dtb')
reg = '/remoteproc/smd-edge/rpm-requests/regulators/'
allowed_changes = {
    reg + 'l2/regulator-min-microvolt', reg + 'l2/regulator-max-microvolt',
    '/soc@0/camss@1b00020/status', '/soc@0/cci@1b0c000/status',
}
allowed_additions = {
    reg + 'l2/phandle', reg + 'l17/phandle',
    '/soc@0/pinctrl@1000000/camss-mclk0-default-state/phandle',
    '/soc@0/camss@1b00020/vdda-supply',
}
new_subtrees = (
    '/cam-vdda-regulator/', '/cam-vddd-regulator/',
    '/soc@0/camss@1b00020/ports/port@0/',
    '/soc@0/cci@1b0c000/i2c-bus@0/camera@37/',
    '/soc@0/pinctrl@1000000/cam-front-default-state/',
    '/soc@0/pinctrl@1000000/cam-vdda-en-default-state/',
    '/soc@0/pinctrl@1000000/cam-vddd-en-default-state/',
)
assert before.keys() <= after.keys(), 'Existing property removed'
changes = {k for k in before if before[k] != after[k]}
assert changes == allowed_changes, changes
additions = after.keys() - before.keys()
assert all(k in allowed_additions or k.startswith(new_subtrees) for k in additions), additions
assert all(after[k] == b'okay\0' for k in allowed_changes if k.endswith('/status'))
for k in allowed_changes:
    if 'microvolt' in k:
        assert struct.unpack('>I', after[k])[0] == 1200000
print(f'DTB verified: {len(before)} existing properties preserved; only {len(changes)} camera-related values changed; {len(additions)} camera properties added')
