"""sheet2.py OUT A:K:D ... : original (top), packed (middle), figure uncut (bottom)"""
import sys;sys.path[:0]=['tools',str(__import__('pathlib').Path(__file__).parent)]
from compare import *;import rhc
J=[tuple(map(int,v.split(':'))) for v in sys.argv[2:]];W=300;o=Image.new('RGBA',(W*len(J),W*3),(118,124,92,255))
for c,(a,k,d) in enumerate(J):
    fr=byid[a][d]['frames'][k];w,h,px=B.decode(fr[0]);X,Y=2*(fr[2]-95)+40,2*(fr[3]-65)+40
    def put(im,r):
        t=Image.new('RGBA',(W,W));t.paste(im,(X,Y));o.alpha_composite(t,(W*c,W*r))
    put(Image.fromarray(np.frombuffer(px,np.uint8).reshape(h,w,4)).resize((2*w,2*h),0),0)
    p,_=rhc.read(fr[0],D/'remade/Characters');put(Image.fromarray(rhc.rgba(p,2*w,2*h)),1)
    n=new(a,k,d);p_=(n.shape[0]//2-110)//2;t=Image.new('RGBA',(W,W));t.paste(Image.fromarray((n+.5).clip(0,255).astype('uint8')),(X-2*(fr[2]-95+p_),Y-2*(fr[3]-65+p_)));o.alpha_composite(t,(W*c,W*2))
o.convert('RGB').save(sys.argv[1])
