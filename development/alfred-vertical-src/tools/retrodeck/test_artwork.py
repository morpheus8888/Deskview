# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
import unittest
from PIL import Image, ImageDraw
from artwork import knob_crop, key_crop

class ArtworkTests(unittest.TestCase):
 def test_rectangular_touch_box_keeps_circular_artwork(self):
  for width,height in [(180,300),(300,180),(240,240)]:
   with self.subTest(size=(width,height)):
    im=Image.new('RGB',(width,height));d=ImageDraw.Draw(im)
    cx=width/2;cy=height/2;r=min(width,height)*.32
    d.ellipse((cx-r,cy-r,cx+r,cy+r),fill='white')
    out=knob_crop(im,dict(left=0,top=0,right=1,bottom=1))
    box=out.convert('RGB').point(lambda x:255 if x>128 else 0).getbbox()
    self.assertLessEqual(abs((box[2]-box[0])-(box[3]-box[1])),1)
    self.assertEqual(out.getpixel((0,0))[3],0)
    self.assertEqual(out.getpixel((120,120))[3],255)
 def test_key_keeps_source_aspect_and_centres_it(self):
  im=Image.new('RGB',(100,100),'white')
  out=key_crop(im,dict(left=0,top=0,right=1,bottom=1))
  self.assertEqual(out.getbbox(),(28,0,92,64))

if __name__=='__main__': unittest.main()
