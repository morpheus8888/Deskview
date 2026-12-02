# SPDX-License-Identifier: MIT
import tempfile
import json
import unittest
from pathlib import Path
from bt_proxy.motion import read_motion
from bt_proxy import proto

class MotionTests(unittest.TestCase):
    def test_native_binary_sensor_has_motion_class_and_distinct_key(self):
        f=proto.decode_fields(proto.encode_motion_sensor_info())
        self.assertEqual(proto.get_field_string(f,5),'motion')
        self.assertNotEqual(proto.MOTION_KEY,proto.AMBIENT_KEY)
        for state in [False,True,None]:
            f=proto.decode_fields(proto.encode_motion_sensor_state(state))
            self.assertEqual(proto.get_field_bool(f,3),state is None)
            if state is not None:self.assertEqual(proto.get_field_bool(f,2),state)
    def test_fresh_clear_movement_stale_and_camera_missing(self):
        with tempfile.TemporaryDirectory() as directory:
            p=Path(directory)/'state.json'
            self.assertIsNone(read_motion(p,100))
            for motion in [False,True]:
                p.write_text(json.dumps({'updated':99,'available':True,'motion':motion}))
                self.assertIs(read_motion(p,100),motion)
                self.assertIsNone(read_motion(p,105))
                self.assertIsNone(read_motion(p,98))
            p.write_text(json.dumps({'updated':99,'available':False,'motion':False}))
            self.assertIsNone(read_motion(p,100))
            p.write_text('{')
            self.assertIsNone(read_motion(p,100))
