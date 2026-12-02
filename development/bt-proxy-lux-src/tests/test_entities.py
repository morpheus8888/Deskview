# SPDX-License-Identifier: MIT
import asyncio,json,math,socket,struct,tempfile,threading,time,unittest
from pathlib import Path
from unittest.mock import Mock,patch
from aioesphomeapi import api_pb2 as pb
from aioesphomeapi import APIClient
from bt_proxy import entities as e,proto
from bt_proxy.api_server import APIServer

class WireTests(unittest.TestCase):
 def test_official_schema_decodes_every_entity_and_zero_unknown(self):
  classes={'number':pb.ListEntitiesNumberResponse,'switch':pb.ListEntitiesSwitchResponse,'binary':pb.ListEntitiesBinarySensorResponse,'text':pb.ListEntitiesTextSensorResponse,'sensor':pb.ListEntitiesSensorResponse,'button':pb.ListEntitiesButtonResponse}
  states={'number':pb.NumberStateResponse,'switch':pb.SwitchStateResponse,'binary':pb.BinarySensorStateResponse,'text':pb.TextSensorStateResponse,'sensor':pb.SensorStateResponse}
  self.assertEqual(len({x.key for x in e.ENTITIES}),len(e.ENTITIES))
  for entity in e.ENTITIES:
   info=classes[entity.kind].FromString(e.info(entity)[1]);self.assertEqual(info.key,entity.key);self.assertTrue(info.name)
   if entity.kind=='button':continue
   value='' if entity.kind=='text' else False if entity.kind in ('binary','switch') else 0
   state=states[entity.kind].FromString(e.state(entity,value)[1]);self.assertFalse(state.missing_state);self.assertEqual(state.state,value)
   unknown=states[entity.kind].FromString(e.state(entity,None)[1]);self.assertTrue(unknown.missing_state)
 def test_official_command_serialization_and_validation(self):
  volume=e.ENTITIES[0]
  for value in (0,30,100):
   self.assertEqual(e.decode_command(51,pb.NumberCommandRequest(key=volume.key,state=value).SerializeToString()),{'command':'volume','value':value})
  for value in (-1,101,math.nan,math.inf,12.5):
   with self.assertRaises(ValueError):e.decode_command(51,pb.NumberCommandRequest(key=volume.key,state=value).SerializeToString())
  for value in (True,False):
   self.assertEqual(e.decode_command(33,pb.SwitchCommandRequest(key=e.ENTITIES[1].key,state=value).SerializeToString()),{'command':'dnd','value':value})
  for msg in (33,62):
   with self.assertRaises(ValueError):e.decode_command(msg,pb.NumberCommandRequest(key=volume.key,state=30).SerializeToString())
 def test_wifi_uses_bounded_iw_fallback_without_publishing_network_names(self):
  with patch.object(Path,'read_text',return_value=''),patch.object(e.subprocess,'run',return_value=Mock(stdout='SSID: private network\n\tsignal: -55 dBm\n')) as call:
   state=e.system_state();self.assertEqual(state['wifi_signal'],-55)
   call.assert_called_once_with(['/usr/sbin/iw','dev','wlan0','link'],capture_output=True,text=True,timeout=1,check=True)
   self.assertNotIn('private network',str(state))
  with patch.object(Path,'read_text',return_value=''),patch.object(e.subprocess,'run',side_effect=e.subprocess.TimeoutExpired('iw',1)):
   self.assertNotIn('wifi_signal',e.system_state())
 def test_camera_metadata_expiry_unknown_and_covered(self):
  with tempfile.TemporaryDirectory() as d:
   p=Path(d)/'state.json'
   for covered in (False,True):
    p.write_text(json.dumps({'updated':99,'available':True,'covered':covered}))
    self.assertEqual(e.camera_metadata(p,100),{'camera_covered':covered,'camera_available':not covered})
    self.assertEqual(e.camera_metadata(p,104),{})
    self.assertEqual(e.camera_metadata(p,98),{})
   p.write_text('{');self.assertEqual(e.camera_metadata(p,100),{})
 def test_body_socket_fragments_and_stale_reply(self):
  for stale in (False,True):
   with tempfile.TemporaryDirectory() as d:
    path=str(Path(d)/'s')
    with socket.socket(socket.AF_UNIX) as server:
     server.bind(path);server.listen(1)
     def respond():
      with server.accept()[0] as client:
       request=client.recv(4096);assert json.loads(request)=={'command':'state'}
       data=json.dumps({'schema':1,'updated':time.monotonic()-(10 if stale else 0),'volume':0}).encode()+b'\n'
       client.sendall(data[:5]);client.sendall(data[5:])
     t=threading.Thread(target=respond);t.start();value=e.body_request({'command':'state'},path);t.join(2)
     self.assertEqual(value is None,stale)
     if value:self.assertEqual(value['volume'],0)
 def test_camera_never_returns_scene_after_cover_closes(self):
  for covered in (False,True):
   with tempfile.TemporaryDirectory() as d:
    path=str(Path(d)/'s')
    with socket.socket(socket.AF_UNIX) as server:
     server.bind(path);server.listen(1)
     data=b'\xff\xd8private-scene\xff\xd9'
     def respond():
      with server.accept()[0] as client:client.sendall(struct.pack('!I',len(data))+data)
     t=threading.Thread(target=respond);t.start()
     with patch.object(e,'camera_metadata',return_value={'camera_covered':covered}):result=e.read_camera(path)
     t.join(2);self.assertEqual(result,None if covered else data)

class OfficialClientTests(unittest.IsolatedAsyncioTestCase):
 async def test_discovery_subscription_command_and_camera_with_official_client(self):
  server=APIServer(Mock(),host='127.0.0.1',port=0)
  values={x.field:(False if x.kind in ('switch','binary') else '' if x.kind=='text' else 30) for x in e.ENTITIES if x.kind!='button'}
  async def refresh():server.bridge.state=values;return values
  async def command(t,data):
   decoded=e.decode_command(t,data);values[decoded['command']]=decoded.get('value');return values
  server.bridge.refresh=refresh;server.bridge.command=command
  slate=Path(e.__file__).with_name('camera-unavailable.jpg').read_bytes()
  async def image():return slate
  server.bridge.image=image
  await server.start();client=APIClient('127.0.0.1',server._server.sockets[0].getsockname()[1],None)
  try:
   await client.connect(login=True)
   entities,services=await client.list_entities_services()
   self.assertEqual(len(entities),len(e.ENTITIES)+3)
   received=[];client.subscribe_states(received.append)
   await asyncio.sleep(.1)
   self.assertTrue(any(x.key==e.ENTITIES[0].key and x.state==30 for x in received))
   client.number_command(e.ENTITIES[0].key,0)
   await asyncio.sleep(.7)
   self.assertTrue(any(x.key==e.ENTITIES[0].key and x.state==0 for x in received))
   client.switch_command(e.ENTITIES[1].key,True)
   await asyncio.sleep(.7)
   self.assertTrue(any(x.key==e.ENTITIES[1].key and x.state is True for x in received))
   client.request_single_image();await asyncio.sleep(.2)
   self.assertTrue(any(x.key==e.CAMERA_KEY and x.data==slate for x in received))
   # A live proxy with a failed body publishes missing states, never remembered switches.
   values.pop('dnd');await asyncio.sleep(.7)
   self.assertTrue(any(x.key==e.ENTITIES[1].key and x.missing_state for x in received))
  finally:
   await client.disconnect();await server.stop()
