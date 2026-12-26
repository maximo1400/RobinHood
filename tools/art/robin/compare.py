"""cmp.py ANIM:FRAME [dirs] : original, new at the pack's size"""
import sys;sys.path[:0]=['tools',str(__import__('pathlib').Path(__file__).parent)]
from look import *
from pathlib import Path
D=Path(__file__).parent;U=110
def new(a,k,d,src='out2'):
    im=Image.open(D/src/f'{a}_{k}.png');q=2;U=im.width//16;x,y=d%4*2*U*q,d//4*2*U*q
    c=np.asarray(im.crop((x,y,x+2*U*q,y+2*U*q))).astype(float);al=c[...,3:]/255;h=lambda v:v.reshape(2*U,q,2*U,q,-1).mean((1,3));A=h(al);return np.dstack([h(c[...,:3]*al)/np.maximum(A,1e-6),A*255]).clip(0,255)
if __name__=='__main__':
    a,k=sys.argv[1].split(':');src=a,k;aa,kk=(3,0) if a=='0' or a=='stand' else (int(a),int(k));dirs=[int(v) for v in (sys.argv[2] if len(sys.argv)>2 else '8,6,4,2,0,13').split(',')];Z=int(sys.argv[3]) if len(sys.argv)>3 else 3
    w,h=130,190;o=Image.new('RGBA',(w*Z*len(dirs),h*Z*2),(120,130,100,255))
    for i,d in enumerate(dirs):
        A=Image.fromarray(cell(byid[aa][d]['frames'][kk])[0]).resize((220,220),0).crop((45,5,175,195));N=Image.fromarray((new(a,k,d)+.5).astype('uint8')).crop((45,5,175,195))
        o.alpha_composite(A.resize((w*Z,h*Z),0),(w*Z*i,0));o.alpha_composite(N.resize((w*Z,h*Z),0),(w*Z*i,h*Z))
    o.convert('RGB').save(D/'cmp2.png')
