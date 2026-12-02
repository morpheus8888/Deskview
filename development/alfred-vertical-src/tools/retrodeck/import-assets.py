# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Recompose original RetroDeck pixels. No replacement artwork is generated."""
from pathlib import Path
from PIL import Image,ImageFilter,ImageStat,ImageDraw,ImageOps
import json,shutil,hashlib,subprocess,sys
up=Path(sys.argv[1]).resolve();dest=Path(__file__).resolve().parents[2]/'crates/spike-ui/ui/retrodeck';dest.mkdir(exist_ok=True)
skins=json.loads(Path(sys.argv[2]).read_text())
from artwork import rect,knob_crop,key_crop
source=up/'core/src/main/assets'
def presets(s):
 if s.get('presetAt'):return s['presetAt']
 p=s.get('presets')
 if not p:return []
 rows=s.get('presetRows',1);cols=6//rows;pw=p['right']-p['left'];ph=p['bottom']-p['top'];gap=pw*(.03 if rows==2 else .015);vgap=ph*(.08 if rows==2 else .03 if rows==6 else 0);bw=(pw-gap*(cols-1))/cols;bh=(ph-vgap*(rows-1))/rows
 return [dict(left=p['left']+(i%cols)*(bw+gap),top=p['top']+(i//cols)*(bh+vgap),right=p['left']+(i%cols)*(bw+gap)+bw,bottom=p['top']+(i//cols)*(bh+vgap)+bh) for i in range(6)]
def crop(im,b,size,pad=0):return im.crop(rect(b,im,pad)).resize(size,Image.Resampling.LANCZOS)
def plate(im,s):
 # Select the quietest unoccupied patch of the actual material, preserving its colour and grain.
 obstacles=[s[k] for k in ['lcd','knob','slot','changer','screen','eq'] if s.get(k)]+[x['box'] for x in s['controls']+s['decorations']+s['trims']]+presets(s)
 body=s['body'];best=None
 for yi in range(2,18):
  for xi in range(2,28):
   l=body['left']+(body['right']-body['left'])*xi/30;t=body['top']+(body['bottom']-body['top'])*yi/20
   b=dict(left=l,top=t,right=l+.018,bottom=t+.022)
   if b['right']>=body['right'] or b['bottom']>=body['bottom']:continue
   if any(b['left']<o['right']+.006 and b['right']>o['left']-.006 and b['top']<o['bottom']+.008 and b['bottom']>o['top']-.008 for o in obstacles):continue
   part=im.crop(rect(b,im));mean=ImageStat.Stat(part).mean
   score=sum(ImageStat.Stat(part).var)+(abs(sum(mean[:3])/3-((s['faceTop']>>16)&255))*.04)
   if best is None or score<best[0]:best=(score,part)
 if best is None:
  b=dict(left=body['left']+.012,top=body['top']+.015,right=body['left']+.025,bottom=body['top']+.03);patch=im.crop(rect(b,im))
 else:patch=best[1]
 out=patch.resize((672,704),Image.Resampling.BILINEAR)
 # Reuse the untouched outer frame of the source radio, with a nine-piece border.
 original=im.crop(rect(body,im));n=min(12,original.height//8)
 for x,y,box,size in [(0,0,(0,0,n,n),(n,n)),(672-n,0,(original.width-n,0,original.width,n),(n,n)),(0,704-n,(0,original.height-n,n,original.height),(n,n)),(672-n,704-n,(original.width-n,original.height-n,original.width,original.height),(n,n)),(n,0,(n,0,original.width-n,n),(672-2*n,n)),(n,704-n,(n,original.height-n,original.width-n,original.height),(672-2*n,n)),(0,n,(0,n,n,original.height-n),(n,704-2*n)),(672-n,n,(original.width-n,n,original.width,original.height-n),(n,704-2*n))]:
  out.paste(original.crop(box).resize(size,Image.Resampling.LANCZOS),(x,y))
 return out
def atlas_function(skins):
 lines=['    public pure function atlas(idx:int,night:bool,pressed:bool)->image {']
 for i,s in enumerate(skins):
  path=s['id']+'/'
  lines.append('        if(idx=='+str(i)+'){ return night ? (pressed ? @image-url("'+path+'night-pressed.png") : @image-url("'+path+'night.png")) : (pressed ? @image-url("'+path+'day-pressed.png") : @image-url("'+path+'day.png")); }')
 lines.append('        return @image-url("classic85/day.png");\n    }\n')
 return '\n'.join(lines)

def preview_function(skins):
 lines=['    public pure function preview(idx:int,night:bool)->image {']
 for i,s in enumerate(skins):
  path=s['id']+'/'
  lines.append('        if(idx=='+str(i)+'){ return night ? @image-url("'+path+'preview-night.png") : @image-url("'+path+'preview-day.png"); }')
 lines.append('        return @image-url("classic85/preview-day.png");\n    }\n')
 return '\n'.join(lines)

def legible_print(color,atlas):
 def rgb(value):return tuple((value>>shift)&255 for shift in [16,8,0])
 def luminance(value):
  channels=[v/255 for v in value];channels=[v/12.92 if v<=.04045 else ((v+.055)/1.055)**2.4 for v in channels]
  return sum(a*b for a,b in zip(channels,[.2126,.7152,.0722]))
 backs=[luminance(atlas.convert('RGB').getpixel((x,y))) for x,y in [(32,24),(180,514),(500,574),(500,670)]]
 def contrast(value):
  fore=luminance(rgb(value));return min((max(fore,back)+.05)/(min(fore,back)+.05) for back in backs)
 return color if contrast(color)>=4.5 else max([0xFFF0E8DC,0xFF121416],key=contrast)

manifest=[];sl=[]
for i,s in enumerate(skins):
 folder=dest/s['id'];folder.mkdir(exist_ok=True)
 base=source/s['art'];keys=presets(s)
 if not keys:keys=[c['box'] for c in s['controls']][:6]
 while len(keys)<6:keys.append(keys[-1])
 for light in ['day','night']:
  normal=Image.open(base/(light+'.webp')).convert('RGB');pressed=Image.open(base/(light+'-pressed.webp')).convert('RGB')
  # Layer white glow exactly as upstream does for illuminated legends.
  if light=='night' and (base/'glow.webp').exists():
   from PIL import ImageChops
   glow=Image.open(base/'glow.webp').convert('RGB');ink=s.get('keyLight') or 0xFFFFA81E
   tint=Image.new('RGB',normal.size,((ink>>16)&255,(ink>>8)&255,ink&255));glow=ImageChops.multiply(glow,tint)
   normal=ImageChops.add(normal,glow);pressed=ImageChops.add(pressed,glow)
  for state,im in [('normal',normal),('pressed',pressed)]:
   atlas=Image.new('RGBA',(1024,1024));atlas.paste(plate(normal,s),(0,0))
   atlas.paste(crop(normal,s['lcd'],(600,160),5),(0,720))
   if s.get('knob'):
    atlas.paste(knob_crop(normal,s['knob']),(704,0))
   for j,k in enumerate(keys):atlas.paste(key_crop(im,k),(704+(j%2)*128,256+(j//2)*80))
   for j,id in enumerate(['prev','play','next','menu','source','display']):
    c=next((v for v in s['controls'] if v['id']==id),None)
    if c:atlas.paste(key_crop(im,c['box']),(704+(j%2)*128,520+(j//2)*80))
   atlas.save(folder/(light+('-pressed' if state=='pressed' else '')+'.png'),optimize=True)
 normal=Image.open(base/'day.webp').convert('RGB');normal.resize((288,162),Image.Resampling.LANCZOS).save(folder/'preview.png',optimize=True)
 ink=s.get('phosphor') or 0xFFFFA81E
 if s['lcdStyle']==3:ink=s.get('backlight') or 0xFFFFA81E
 lcd_ink=0xFF141B18 if s['lcdStyle']==3 else ink
 panel_night=s.get('backlight') or 0xFFFFA81E
 panel_day=s.get('panelDay') or panel_night
 # Include the real rendered preview and day/night/pressed atlases, all loaded on demand by Slint.
 print_color=legible_print(s['printColor'],Image.open(folder/'day.png'))
 print_night=legible_print(0xFFD2C7B7,Image.open(folder/'night.png'))
 fields=[f'print-night:#{print_night&0xffffff:06x}',f'id:"{s["id"]}"',f'name:"{s["name"]}"',f'era:"{s["era"]}"',f'ink:#{ink&0xffffff:06x}',f'reflective:{str(s["lcdStyle"]==3).lower()}',f'lcd-ink:#{lcd_ink&0xffffff:06x}',f'panel-day:#{panel_day&0xffffff:06x}',f'panel-night:#{panel_night&0xffffff:06x}',f'print-color:#{print_color&0xffffff:06x}',f'has-knob:{str(bool(s.get("knob"))).lower()}']
 for field,file in []:fields.append(f'{field}:@image-url("{s["id"]}/{file}")')
 sl.append('{'+','.join(fields)+'}')
 manifest.append({'id':s['id'],'name':s['name'],'era':s['era'],'upstream_art':s['art']})
(dest/'skins.slint').write_text('// SPDX-License-Identifier: GPL-3.0-or-later\n// SPDX-FileCopyrightText: 2026 Andrea Mattera\n// Original skin artwork and definitions: Copyright (c) 2026 maxhayim, MIT (LICENSE-RetroDeck).\nexport struct RetroSkin {id:string,name:string,era:string,ink:color,reflective:bool,lcd-ink:color,panel-day:color,panel-night:color,print-color:color,print-night:color,has-knob:bool}\nexport global RetroDeck {out property <[RetroSkin]> skins: [\n'+',\n'.join(sl)+'\n];\n'+atlas_function(skins)+preview_function(skins)+'}\n')
shutil.copy2(up/'LICENSE',dest/'LICENSE-RetroDeck')
fonts=dest/'fonts';fonts.mkdir(exist_ok=True)
for f in ['DSEG14Classic-BoldItalic.ttf','DSEG7Classic-BoldItalic.ttf','DSEG-LICENSE.txt']:shutil.copy2(source/'fonts'/f,fonts/f)
for f in ['BarlowSemiCondensed-Medium.ttf','BarlowSemiCondensed-SemiBold.ttf','OFL.txt']:shutil.copy2(up/'tools/blender/fonts'/f,fonts/f)
revision=subprocess.check_output(['git','rev-parse','HEAD'],cwd=up,text=True).strip()
(dest/'manifest.json').write_text(json.dumps({'upstream':'https://github.com/maxhayim/RetroDeck','revision':revision,'skins':manifest,'adaptation':'Original rendered pixels cropped/resized and recomposed for a 672x704 portrait radio panel; day/night/pressed states retained.'},indent=2)+'\n')
print('Imported',len(skins),'skins;',round(sum(f.stat().st_size for f in dest.rglob('*') if f.is_file())/1048576,2),'MiB of compressed original artwork and fonts')
