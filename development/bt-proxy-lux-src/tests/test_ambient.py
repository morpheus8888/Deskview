# SPDX-License-Identifier: MIT
import struct
import unittest
from unittest.mock import Mock, patch
from bt_proxy import ambient, proto
from bt_proxy.api_server import APIConnection

class AmbientTests(unittest.TestCase):
    def test_measurement_metadata_and_real_zero(self):
        fields=proto.decode_fields(proto.encode_ambient_sensor_info())
        self.assertEqual(proto.get_field_string(fields, 6), "lx")
        self.assertEqual(proto.get_field_string(fields, 9), "illuminance")
        self.assertEqual(proto.get_field_varint(fields, 10), 1)
        fields=proto.decode_fields(proto.encode_ambient_sensor_state(0.0))
        self.assertEqual(struct.unpack("<f", fields[2][0][1])[0], 0.0)
        self.assertFalse(proto.get_field_bool(fields, 3))
        self.assertTrue(proto.get_field_bool(proto.decode_fields(proto.encode_ambient_sensor_state(None)), 3))
    def test_lux_scale_and_no_proximity_register_access(self):
        stream=Mock();stream.fileno.return_value=7
        context=Mock();context.__enter__=Mock(return_value=stream);context.__exit__=Mock(return_value=False)
        bus=Mock();bus.open.return_value=context
        with patch.object(ambient,"find_bus",return_value=bus), patch.object(ambient.fcntl,"ioctl"), patch.object(ambient,"_word",side_effect=[2 << 6, 1000]) as word:
            self.assertAlmostEqual(ambient.read_lux(), 6.0)
            self.assertEqual([x.args[1] for x in word.call_args_list], [0,9])
    def test_als_power_on_changes_only_the_als_shutdown_bit(self):
        stream=Mock();stream.fileno.return_value=7
        context=Mock();context.__enter__=Mock(return_value=stream);context.__exit__=Mock(return_value=False)
        bus=Mock();bus.open.return_value=context
        with patch.object(ambient,"find_bus",return_value=bus), patch.object(ambient.fcntl,"ioctl"), patch.object(ambient,"_word",side_effect=[0x81,0]) as word:
            self.assertIsNone(ambient.read_lux())
            self.assertEqual(word.call_args_list[-1].args, (7,0,0x80))

class SubscriptionTests(unittest.IsolatedAsyncioTestCase):
    async def test_entity_announced_before_list_done_and_initial_state_sent(self):
        server=Mock();server.ambient_lux=12.5;server.motion_state=False;server.bridge.state={}
        conn=APIConnection(Mock(),Mock(),server);sent=[]
        conn._send_message=lambda kind,data:sent.append((kind,data))
        await conn._handle_list_entities(b"")
        self.assertEqual([x[0] for x in sent[:2]], [16,12])
        self.assertEqual(sent[-1][0], proto.MSG_LIST_ENTITIES_DONE_RESPONSE)
        sent.clear()
        await conn._handle_subscribe_states(b"")
        self.assertEqual(sent[0][0],25)
        self.assertEqual(sent[1][0],21)
        self.assertEqual(struct.unpack("<f",proto.decode_fields(sent[0][1])[2][0][1])[0],12.5)
