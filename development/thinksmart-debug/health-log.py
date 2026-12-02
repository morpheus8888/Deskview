#!/usr/bin/python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Bounded, read-only resource snapshots for a ThinkSmart freeze investigation."""
import json
from pathlib import Path
import time

def read(path):
    try: return Path(path).read_text().strip()
    except OSError: return None

def snapshot():
    mem={}
    for line in (read('/proc/meminfo') or '').splitlines():
        key, value=line.split(':',1)
        if key in ('MemAvailable','MemFree','SwapFree','CmaFree','CmaTotal','Slab','SUnreclaim'): mem[key]=value.strip()
    processes=[]
    for p in Path('/proc').glob('[0-9]*'):
        try: name=(p/'exe').resolve(strict=True).name
        except OSError: continue
        if name not in ('home-companion','home-companion-web','home-companion-camera','thinksmart-motion','squeezelite','python','python3','python3.13'): continue
        status=read(p/'status') or ''
        wanted={}
        for line in status.splitlines():
            if line.split(':',1)[0] in ('State','VmRSS','VmSwap','Threads'): wanted[line.split(':',1)[0]]=line.split(':',1)[1].strip()
        try: descriptors=len(list((p/'fd').iterdir()))
        except OSError: descriptors=None
        threads=[]
        if name in ('home-companion','home-companion-camera','thinksmart-motion'):
            for task in sorted((p/'task').glob('[0-9]*'),key=lambda t:int(t.name))[:96]:
                raw=read(task/'stat')
                if not raw: continue
                fields=raw[raw.rfind(')')+2:].split()
                thread=dict(tid=int(task.name),name=read(task/'comm'),state=fields[0],wchan=read(task/'wchan'),cpu_ticks=int(fields[11])+int(fields[12]))
                if fields[0]=='D':thread['kernel_stack']=read(task/'stack')
                threads.append(thread)
        processes.append(dict(pid=int(p.name),name=name,status=wanted,wchan=read(p/'wchan'),fds=descriptors,threads=threads))
    groups={}
    for name in ('home-companion','home-companion-web','bt-proxy','thinksmart-motion'):
        root=Path('/sys/fs/cgroup/system.slice')/(name+'.service')
        groups[name]={k:read(root/k) for k in ('memory.current','memory.events','cgroup.freeze','pids.current')}
    return dict(uptime=read('/proc/uptime'),memory=mem,pressure={k:read('/proc/pressure/'+k) for k in ('cpu','memory','io')},processes=processes,cgroups=groups,wifi=read('/sys/class/net/wlan0/operstate'),ui_heartbeat=read('/run/home-companion-ui-heartbeat.json'))
while True:
    try: print(json.dumps(snapshot(),separators=(',',':')),flush=True)
    except Exception as error: print('health snapshot failed: '+type(error).__name__,flush=True)
    time.sleep(5)
