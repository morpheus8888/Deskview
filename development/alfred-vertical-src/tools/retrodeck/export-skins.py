# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Evaluate the upstream Android-free layout definitions without changing their coordinates."""
from pathlib import Path
import re,subprocess,json,sys
up=Path(sys.argv[1]).resolve()/'core/src/main/java/com/maxhayim/retrodeck/core'
output=Path(sys.argv[2]).resolve();output.mkdir(parents=True,exist_ok=True)
s=(up/'Skins.java').read_text();s=re.sub(r'/\*.*?\*/|//[^\n]*','',s,flags=re.S)
const='\n'.join('const '+m[0]+'='+m[1]+';' for m in re.findall(r'public static final String (\w+)\s*=\s*("[^"]+");',s))
functions=[]
for m in re.finditer(r'private static Skin (\w+)\(([^)]*)\)\s*\{',s):
 start=m.end();depth=1;i=start;quote=False;escape=False
 while depth:
  c=s[i]
  if quote:
   if escape:escape=False
   elif c=='\\':escape=True
   elif c=='"':quote=False
  elif c=='"':quote=True
  elif c=='{':depth+=1
  elif c=='}':depth-=1
  i+=1
 b=s[start:i-1]
 # Array initializer braces only: every upstream array declaration ends at its semicolon.
 b=re.sub(r'new (?:String|int|float|Box)\s*\[\]\s*\{([^;]*)\}',lambda m:'['+m[1].replace('{','[').replace('}',']')+']',b)
 b=re.sub(r'\b(String|int|float|Box)(\[\])+\s+(\w+)\s*=\s*\{([^;]*)\}',lambda m:'let '+m[3]+' = ['+m[4].replace('{','[').replace('}',']')+']',b)
 b=re.sub(r'for\s*\(\s*(?:String|float|int|Box)\s+(\w+)\s*:\s*([^)]*)\)',r'for (const \1 of \2)',b)
 b=re.sub(r'\b(?:Skin|String|float|int|boolean|Box)(?:\[\])*\s+(\w+)\s*=',r'let \1 =',b)
 b=re.sub(r'new int\[(\d+)\]',r'new Array(\1).fill(0)',b)
 b=re.sub(r'(?<=\d)f\b','',b)
 params=re.sub(r'\bboolean\s+','',m[2])
 functions.append('function '+m[1]+'('+params+'){'+b+'}')
script='''class Box {
 constructor(left,top,right,bottom){Object.assign(this,{left,top,right,bottom})}
 width(){return this.right-this.left} height(){return this.bottom-this.top}
}
class Skin {
 static LCD_SEGMENT=0;static LCD_DOT=1;static LCD_MODERN=2;static LCD_REFLECTIVE=3;
 static POWER='power';static SOURCE='source';static PREV='prev';static PLAY='play';static NEXT='next';static DISPLAY='display';static MENU='menu';static VOL_DOWN='vol_down';static VOL_UP='vol_up';
 constructor(id,name,era,din,faceTop,faceBottom,bezel,lcdBack,lcdFrame,buttonFace,buttonEdge,printColor,lcdStyle,corner){
  Object.assign(this,{id,name,era,din,faceTop,faceBottom,bezel,lcdBack,lcdFrame,buttonFace,buttonEdge,printColor,lcdStyle,corner,body:new Box(0,0,1,1),controls:[],decorations:[],trims:[],units:[],zones:{},presetRows:1});
 }
 control(id,label,...args){const box=args[0] instanceof Box?args[0]:new Box(...args);const value={id,label,box};if(id)this.controls.push(value);else this.decorations.push(value);return this;}
 decor(label,...args){return this.control(null,label,...args)}
 trim(label,...args){this.trims.push({label,box:args[0] instanceof Box?args[0]:new Box(...args)});return this;}
 zone(id,...args){this.zones[id]=args[0] instanceof Box?args[0]:new Box(...args);return this;}
}
const Zones={HEADER:'header',LCD:'lcd',FACEPLATE:'faceplate',CORNER:'corner',VISUALIZER:'visualizer'};
Array.prototype.add=function(v){this.push(v)};
const face=new Box(.02,.48,.98,.97);
function single(s){s.body=face;s.screen=new Box(.10,.06,.90,.40)}
function inBox(l,t,r,b){return new Box(face.left+l*face.width(),face.top+t*face.height(),face.left+r*face.width(),face.top+b*face.height())}
'''+const+'\n'+'\n'.join(functions)
script=re.sub(r'\bin\(', 'inBox(',script)
order=re.search(r'public static synchronized List<Skin> all\(\).*?return all;',s,re.S)[0]
calls=re.findall(r'all\.add\((.*?)\);',order)
script+='\nprocess.stdout.write(JSON.stringify(['+','.join(calls)+']));\n'
(output/'export-skins.js').write_text(script)
r=subprocess.run(['node','-'],input=script,text=True,capture_output=True)
if r.returncode:print(r.stderr);raise SystemExit(r.returncode)
data=json.loads(r.stdout);assert len(data)==35
(output/'skins-upstream.json').write_text(json.dumps(data,indent=2)+'\n')
print('Exported',len(data),'original skin definitions')
