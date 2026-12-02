# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
from pathlib import Path
import subprocess,re,os
w=Path(__file__).resolve().parents[2]
base=w/'development/squeezelite-unified-src'
if not (w/'development/alfred-buildroot').is_dir() or not (base/'headers/root').is_dir():
 raise SystemExit('Download the buildroot and Squeezelite development dependencies before rebuilding; see development/README.md. The packaged installer does not require them.')
src=next(base.glob('squeezelite-2.0.0-*'));p=src/'slimproto.c';s=p.read_text()
helper='''/* Alfred owns the master gain, as with its UxPlay receiver. Keep mute immediate. */
static u32_t hc_master_gain(u32_t gain) {
    const char *managed = getenv("HOME_COMPANION_MASTER_VOLUME");
    return managed && !strcmp(managed, "1") && gain ? FIXED_ONE : gain;
}

'''
if 'static u32_t hc_master_gain' not in s:
 s=s.replace('static void process_audg(u8_t *pkt, int len) {',helper+'static void process_audg(u8_t *pkt, int len) {',1)
 old='set_volume(audg->adjust ? audg->gainL : FIXED_ONE, audg->adjust ? audg->gainR : FIXED_ONE);';new='set_volume(hc_master_gain(audg->adjust ? audg->gainL : FIXED_ONE), hc_master_gain(audg->adjust ? audg->gainR : FIXED_ONE));';assert old in s;s=s.replace(old,new,1);p.write_text(s)
# Exercise the exact helper used by the receiver, including its unchanged default path.
test=base/'master-volume-test.c';test.write_text('#include <stdlib.h>\n#include <string.h>\n#include <stdint.h>\n#include <assert.h>\ntypedef uint32_t u32_t;\n#define FIXED_ONE 65536\n'+helper+'''int main(void){
 unsetenv("HOME_COMPANION_MASTER_VOLUME");assert(hc_master_gain(1234)==1234);
 setenv("HOME_COMPANION_MASTER_VOLUME","1",1);assert(hc_master_gain(1234)==65536);assert(hc_master_gain(65536)==65536);assert(hc_master_gain(0)==0);
 setenv("HOME_COMPANION_MASTER_VOLUME","0",1);assert(hc_master_gain(1234)==1234);return 0;}
''');subprocess.run(['cc','-Wall','-Wextra','-o',str(base/'master-volume-test'),str(test)],check=True);subprocess.run([str(base/'master-volume-test')],check=True)
lib=base/'headers/root/usr/lib/aarch64-linux-gnu'
for p in lib.glob('*.so'):
 if p.is_symlink() and not p.exists():
  target=lib/os.readlink(p);stem=p.name+'.';matches=[f for f in lib.glob(stem+'*') if f.is_file()]
  if matches and not target.exists():target.symlink_to(matches[0].name)
b=['bwrap','--unshare-user','--uid','0','--gid','0','--bind',str(w/'development/alfred-buildroot'),'/', '--bind',str(w),'/tmp/work','--bind',str(base/'headers/root'),'/tmp/squeeze-deps','--proc','/proc','--dev-bind','/dev','/dev','--chdir','/tmp/work/development/squeezelite-unified-src/'+src.name]
opts='-DDSD -DFFMPEG -DRESAMPLE -DVISEXPORT -DLINKALL -DIR -DUSE_SSL -DOPUS -I/tmp/squeeze-deps/usr/include -I/tmp/squeeze-deps/usr/include/aarch64-linux-gnu -I/tmp/squeeze-deps/usr/include/opus'
subprocess.run(b+['make','clean'],check=True)
subprocess.run(b+['make','-j4','CC=aarch64-linux-gnu-gcc','CFLAGS=-Wall -fPIC -O2 -fstack-protector-strong -Wformat -Werror=format-security -D_FORTIFY_SOURCE=2','OPTS='+opts,'LDFLAGS=-L/tmp/squeeze-deps/usr/lib/aarch64-linux-gnu -Wl,--allow-shlib-undefined -Wl,-z,relro,-z,now'],check=True)
print('Squeezelite same-version master-volume build and gain tests passed')
