# SPDX-License-Identifier: MIT
"""Native ESPHome entities backed by the body's bounded Unix socket, never shadow settings."""
from __future__ import annotations
import asyncio
from dataclasses import dataclass
import json
import math
from pathlib import Path
import socket
import subprocess
import struct
import time
import tomllib
from . import proto

CONTROL = "/run/home-companion/control.sock"
CAMERA_SOCKET = "/run/thinksmart-motion/camera.sock"
CAMERA_KEY = 0x414C00F0
MAX_IMAGE = 2 * 1024 * 1024

@dataclass(frozen=True)
class Entity:
    key: int
    kind: str
    field: str
    name: str
    icon: str = ""
    unit: str = ""
    device_class: str = ""
    minimum: float = 0
    maximum: float = 100
    diagnostic: bool = False

# Explicit stable keys: adding an entity must never rename any existing HA entity.
ENTITIES = (
    Entity(0x414C0001,"number","volume","Volume generale","mdi:volume-high","%"),
    Entity(0x414C0002,"switch","dnd","Non disturbare","mdi:bell-sleep"),
    Entity(0x414C0003,"switch","dnd_follow","Non disturbare segui Home Assistant","mdi:home-sync"),
    Entity(0x414C0004,"switch","microphone","Microfono","mdi:microphone"),
    Entity(0x414C0005,"switch","airplay","Ricevitore AirPlay","mdi:cast-audio"),
    Entity(0x414C0006,"switch","squeezelite","Ricevitore Music Assistant","mdi:music"),
    Entity(0x414C0007,"number","brightness","Luminosità schermo","mdi:brightness-6","%",minimum=5),
    Entity(0x414C0008,"switch","brightness_auto","Luminosità automatica","mdi:brightness-auto"),
    Entity(0x414C0009,"switch","motion_screen","Schermo automatico con movimento","mdi:motion-sensor"),
    Entity(0x414C000A,"number","motion_timeout","Timeout schermo","mdi:timer-outline","min",minimum=1,maximum=60),
    Entity(0x414C000B,"switch","dimming","Attenuazione schermo inattivo","mdi:brightness-4"),
    Entity(0x414C000C,"switch","screen","Schermo","mdi:monitor"),
    Entity(0x414C000D,"binary","microphone_blocked","Microfono bloccato fisicamente","mdi:microphone-off"),
    Entity(0x414C000E,"binary","camera_covered","Fotocamera coperta","mdi:camera-off"),
    Entity(0x414C000F,"binary","camera_available","Fotocamera disponibile","mdi:camera"),
    Entity(0x414C0010,"binary","dnd_available","Regola Non disturbare disponibile","mdi:bell-check",diagnostic=True),
    Entity(0x414C0011,"binary","media_playing","Riproduzione musicale","mdi:play-circle"),
    Entity(0x414C0012,"binary","ha_linked","Account Home Assistant collegato","mdi:home-assistant",diagnostic=True),
    Entity(0x414C0013,"binary","body_online","Assistente disponibile","mdi:heart-pulse",device_class="connectivity",diagnostic=True),
    Entity(0x414C0014,"text","phase","Fase assistente","mdi:account-voice"),
    Entity(0x414C0015,"text","page","Pagina schermo","mdi:monitor-dashboard",diagnostic=True),
    Entity(0x414C0016,"text","media_source","Sorgente musicale","mdi:music-box"),
    Entity(0x414C0017,"text","media_title","Brano musicale","mdi:music-note"),
    Entity(0x414C0018,"sensor","brightness_actual","Luminosità schermo effettiva","mdi:brightness-5","%"),
    Entity(0x414C0019,"sensor","uptime","Tempo di attività","mdi:clock-outline","s","duration",diagnostic=True),
    Entity(0x414C001A,"sensor","memory_available","Memoria disponibile","mdi:memory","MiB",diagnostic=True),
    Entity(0x414C001B,"sensor","cpu_temperature","Temperatura processore","mdi:thermometer","°C","temperature",diagnostic=True),
    Entity(0x414C001C,"sensor","wifi_signal","Segnale Wi-Fi","mdi:wifi","dBm","signal_strength",diagnostic=True),
    Entity(0x414C001D,"button","home","Mostra Home","mdi:home"),
    Entity(0x414C001E,"button","stop","Interrompi voce e avvisi","mdi:stop-circle"),
)
BY_KEY = {e.key:e for e in ENTITIES}
INFO_IDS = {"number":49,"switch":17,"binary":12,"text":18,"sensor":16,"button":61}
STATE_IDS = {"number":50,"switch":26,"binary":21,"text":27,"sensor":25}

def fixed(fields, field):
    data = proto.get_field_bytes(fields,field)
    if len(data)!=4: raise ValueError("invalid fixed32")
    return struct.unpack("<I",data)[0]

def floating(field,value):
    return proto.encode_varint((field<<3)|proto.FIXED32)+struct.pack("<f",value)

def display_language(config=Path('/etc/home-companion/home-companion.toml'),
                     settings=Path('/var/lib/home-companion/settings.toml')):
    for path, section in ((settings, None), (config, 'character')):
        try:
            values = tomllib.loads(path.read_text())
            language = (values if section is None else values.get(section, {})).get('language')
        except (OSError, ValueError):
            continue
        if isinstance(language, str) and language:
            return language.split('-')[0].lower()
    return 'en'


ENGLISH_NAMES = {
    'volume': 'Master volume',
    'dnd': 'Do not disturb',
    'dnd_follow': 'Follow Home Assistant quiet hours',
    'microphone': 'Microphone',
    'airplay': 'AirPlay receiver',
    'squeezelite': 'Music Assistant receiver',
    'brightness': 'Screen brightness',
    'brightness_auto': 'Automatic brightness',
    'motion_screen': 'Motion wake',
    'motion_timeout': 'Screen timeout',
    'dimming': 'Idle dimming',
    'screen': 'Screen',
    'microphone_blocked': 'Physical microphone block',
    'camera_covered': 'Camera covered',
    'camera_available': 'Camera available',
    'dnd_available': 'Quiet hours rule available',
    'media_playing': 'Media playing',
    'ha_linked': 'Home Assistant account linked',
    'body_online': 'Companion online',
    'phase': 'Assistant phase',
    'page': 'Screen page',
    'media_source': 'Media source',
    'media_title': 'Media title',
    'brightness_actual': 'Actual screen brightness',
    'uptime': 'Uptime',
    'memory_available': 'Available memory',
    'cpu_temperature': 'CPU temperature',
    'wifi_signal': 'Wi-Fi signal',
    'home': 'Show Home',
    'stop': 'Stop speech and alerts',
}


def info(e, language='en'):
    label = e.name if language == 'it' else ENGLISH_NAMES[e.field]
    out=proto.encode_field_string(1,"alfred_"+e.field)+proto.encode_field_fixed32(2,e.key)+proto.encode_field_string(3,label)
    icon_field=8 if e.kind=="binary" else 5
    out+=proto.encode_field_string(icon_field,e.icon)
    if e.kind=="number":
        out+=floating(6,e.minimum)+floating(7,e.maximum)+floating(8,1)+proto.encode_field_string(11,e.unit)+proto.encode_field_varint(12,1)
        if e.diagnostic: out+=proto.encode_field_varint(10,2)
    elif e.kind=="sensor":
        out+=proto.encode_field_string(6,e.unit)+proto.encode_field_varint(7,1)+proto.encode_field_string(9,e.device_class)+proto.encode_field_varint(10,1)
        if e.diagnostic: out+=proto.encode_field_varint(13,2)
    elif e.kind=="binary":
        out+=proto.encode_field_string(5,e.device_class)
        if e.diagnostic: out+=proto.encode_field_varint(9,2)
    else:
        if e.diagnostic: out+=proto.encode_field_varint(8 if e.kind=="switch" else 7,2)
    return INFO_IDS[e.kind],out

def state(e,value):
    out=proto.encode_field_fixed32(1,e.key)
    if value is None:
        out+=proto.encode_field_bool(4 if e.kind=="switch" else 3,True)
    elif e.kind in ("switch","binary"):
        out+=proto.encode_field_bool(2,value)
    elif e.kind=="text": out+=proto.encode_field_string(2,str(value)[:255])
    else: out+=floating(2,value)
    return STATE_IDS[e.kind],out

def decode_command(msg_type,data):
    fields=proto.decode_fields(data); e=BY_KEY.get(fixed(fields,1))
    kind={33:"switch",51:"number",62:"button"}.get(msg_type)
    if e is None or e.kind!=kind: raise ValueError("unknown command key")
    out={"command":e.field}
    if kind=="switch": out["value"]=proto.get_field_bool(fields,2)
    if kind=="number":
        raw=proto.get_field_bytes(fields,2,b"\0"*4)
        if len(raw)!=4: raise ValueError("invalid number")
        value=struct.unpack("<f",raw)[0]
        if not math.isfinite(value) or not e.minimum<=value<=e.maximum or value!=round(value):
            raise ValueError("number outside range")
        out["value"]=int(value)
    return out

def body_request(command,path=CONTROL):
    try:
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as conn:
            conn.settimeout(3);conn.connect(path)
            conn.sendall(json.dumps(command,separators=(",",":")).encode()+b"\n")
            data=bytearray()
            while len(data)<=16384:
                chunk=conn.recv(4096)
                if not chunk: break
                data+=chunk
                if b"\n" in data:break
            if len(data)>16384: return None
        value=json.loads(data)
        age=time.monotonic()-float(value["updated"])
        if value.get("schema")!=1 or not math.isfinite(age) or not 0<=age<5:return None
        return value
    except (OSError,ValueError,TypeError,KeyError):return None

def camera_metadata(path=Path("/run/thinksmart-motion/state.json"),now=None):
    try:
        v=json.loads(path.read_text());age=(time.monotonic() if now is None else now)-float(v["updated"])
        if not math.isfinite(age) or not 0<=age<5:return {}
        covered=v.get("covered")
        return {"camera_covered":covered if isinstance(covered,bool) else None,
                "camera_available":v.get("available") is True and covered is False}
    except (OSError,ValueError,TypeError,KeyError):return {}

def system_state():
    out={}
    for field,path,scale in [("uptime","/proc/uptime",1),("cpu_temperature","/sys/class/thermal/thermal_zone0/temp",1000)]:
        try: out[field]=round(float(Path(path).read_text().split()[0])/scale,1)
        except (OSError,ValueError,IndexError):pass
    try:
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemAvailable:"):out["memory_available"]=round(float(line.split()[1])/1024,1)
    except (OSError,ValueError,IndexError):pass
    try:
        for line in Path("/proc/net/wireless").read_text().splitlines():
            if line.strip().startswith("wlan0:"):out["wifi_signal"]=float(line.split()[3].rstrip("."))
    except (OSError,ValueError,IndexError):pass
    if "wifi_signal" not in out:
        try:
            # Modern cfg80211 drivers can omit /proc/net/wireless entirely.
            link=subprocess.run(["/usr/sbin/iw","dev","wlan0","link"],capture_output=True,text=True,timeout=1,check=True)
            for line in link.stdout.splitlines():
                if line.strip().startswith("signal:"):
                    signal=float(line.split()[1])
                    if math.isfinite(signal) and -150<=signal<=0:out["wifi_signal"]=signal
        except (OSError,ValueError,IndexError,subprocess.SubprocessError):pass
    return out

def snapshot():
    body=body_request({"command":"state"})
    return {**(body or {}),"body_online":body is not None,**camera_metadata()}

def read_camera(path=CAMERA_SOCKET):
    """A fresh frame from the sole acquisition owner. No image cache or files."""
    try:
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as conn:
            conn.settimeout(4);conn.connect(path)
            def exact(n):
                data=bytearray()
                while len(data)<n:
                    chunk=conn.recv(n-len(data))
                    if not chunk: raise OSError("camera closed")
                    data+=chunk
                return data
            length=struct.unpack("!I",exact(4))[0]
            if not 0<length<=MAX_IMAGE:return None
            data=bytes(exact(length))
        if not data.startswith(b"\xff\xd8") or not data.endswith(b"\xff\xd9"):return None
        # Check the physical-cover metadata again after transfer.
        if camera_metadata().get("camera_covered") is not False:return None
        return data
    except (OSError,ValueError):return None

class Bridge:
    def __init__(self):
        self.state={}
        self.commands=asyncio.Lock()
        self.camera_lock=asyncio.Lock()
        self.last_image_at=0.
        self.diagnostics={}
        self.diagnostics_at=-30.
    async def refresh(self):
        now=time.monotonic()
        if now-self.diagnostics_at>=30:
            self.diagnostics=await asyncio.to_thread(system_state)
            self.diagnostics_at=now
        self.state={**await asyncio.to_thread(snapshot),**self.diagnostics}
        return self.state
    async def command(self,msg_type,data):
        command=decode_command(msg_type,data)
        async with self.commands:
            # The response is a snapshot, not an optimistic acknowledgement.
            return await asyncio.to_thread(body_request,command)
    async def image(self):
        async with self.camera_lock:
            delay=1.-(time.monotonic()-self.last_image_at)
            if delay>0:await asyncio.sleep(delay)
            data=await asyncio.to_thread(read_camera)
            self.last_image_at=time.monotonic()
            return data or Path(__file__).with_name("camera-unavailable.jpg").read_bytes()
