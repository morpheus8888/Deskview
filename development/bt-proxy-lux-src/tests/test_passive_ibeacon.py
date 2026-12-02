"""Offline regression for passive filters; imports no live configuration."""
import unittest
from bt_proxy.ble_manager import PASSIVE_SCAN_OR_PATTERNS


def matches(packet):
    fields = []
    offset = 0
    while offset < len(packet):
        size = packet[offset]
        if not size or offset + 1 + size > len(packet):
            break
        fields.append((packet[offset + 1], packet[offset + 2:offset + 1 + size]))
        offset += size + 1
    return any(kind == int(pattern.ad_data_type)
               and data[pattern.start_position:pattern.start_position + len(pattern.content_of_pattern)] == pattern.content_of_pattern
               for kind, data in fields for pattern in PASSIVE_SCAN_OR_PATTERNS)


class PassiveIBeaconTests(unittest.TestCase):
    def test_pixel_flagless_ibeacon(self):
        self.assertTrue(matches(bytes.fromhex('1aff4c0002150975c4a1bfe240649095da8f4893a1c600649c44c5')))

    def test_existing_flags(self):
        for flags in ('06', '1a'):
            with self.subTest(flags=flags):
                self.assertTrue(matches(bytes.fromhex('0201' + flags)))

    def test_unrelated_manufacturer_is_not_ibeacon(self):
        self.assertFalse(matches(bytes.fromhex('05ff4c001005')))
        self.assertFalse(matches(bytes.fromhex('05ff59000215')))


if __name__ == '__main__':
    unittest.main()
