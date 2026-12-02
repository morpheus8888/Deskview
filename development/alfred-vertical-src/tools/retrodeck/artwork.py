# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Aspect-preserving crops for baked radio artwork."""
from PIL import Image,ImageDraw,ImageOps
def rect(b,im,pad=0):
 return (max(0,round(b['left']*im.width)-pad),max(0,round(b['top']*im.height)-pad),min(im.width,round(b['right']*im.width)+pad),min(im.height,round(b['bottom']*im.height)+pad))
def knob_crop(im,b):
 # Skin boxes are touch targets, often rectangular. The rendered knob uses
 # the smaller physical dimension; never stretch that rectangle into a square.
 l,t,r,bottom=rect(b,im);side=min(r-l,bottom-t);cx=(l+r)/2;cy=(t+bottom)/2
 part=im.crop((round(cx-side/2),round(cy-side/2),round(cx+side/2),round(cy+side/2))).resize((240,240),Image.Resampling.LANCZOS).convert('RGBA')
 mask=Image.new('L',(960,960));ImageDraw.Draw(mask).ellipse((54,54,906,906),fill=255)
 part.putalpha(mask.resize((240,240),Image.Resampling.LANCZOS));return part

def key_crop(im,b):
 part=ImageOps.contain(im.crop(rect(b,im,2)),(120,64),Image.Resampling.LANCZOS)
 out=Image.new('RGBA',(120,64));out.paste(part,((120-part.width)//2,(64-part.height)//2));return out

