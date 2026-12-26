"""pack.py ANIM... : write the baked frames into a trial copy of the HD folder (links to the real one, own Robin files)."""
import sys,os,struct,zlib;sys.path[:0]=['tools',str(__import__('pathlib').Path(__file__).parent)]
from compare import *;from shadow import verts,shade;import rhc
REAL=Path.home()/'.local/share/robinhood-rs/hd';T=D/'hd'
(T/'Characters').mkdir(parents=True,exist_ok=True)
for p in REAL.iterdir():
    if p.name!='Characters' and not (T/p.name).exists(): (T/p.name).symlink_to(p)
for p in (REAL/'Characters').iterdir():
    if not (T/'Characters'/p.name).exists(): (T/'Characters'/p.name).symlink_to(p)
new_={};lost=[]
for a in map(int,sys.argv[1:]):
    for k in range(len(byid[a][0]['frames'])):
        v,f=verts(a,k)
        for d in range(16):
            fr=byid[a][d]['frames'][k]
            if fr[0] in new_: continue
            n=new(a,k,d);W_=n.shape[0];p_=(W_//2-110)//2;sh=shade(v,f,d,0,0,2,W_//2,p_);C=np.full((W_,W_),0x7c0,'<u2');C[sh]=0x1f
            q=n[...,:3];c=((q[...,0]*31/255+.5).astype(int)<<11)|((q[...,1]*63/255+.5).astype(int)<<5)|(q[...,2]*31/255+.5).astype(int)
            c[c==0x7c0]=0x7a0;c[c==0x7e0]=0x7a0;c[c==0x1f]=0x1e
            m=n[...,3]>=112;C[m]=c[m]
            w,h=B.frames[fr[0]][:2];X,Y=2*(fr[2]-95+p_),2*(fr[3]-65+p_);o=np.full((2*h,2*w),0x7c0,'<u2')
            y1,x1,y2,x2=max(Y,0),max(X,0),min(Y+2*h,W_),min(X+2*w,W_);o[y1-Y:y2-Y,x1-X:x2-X]=C[y1:y2,x1:x2]
            lost.append((int(m.sum()-((o!=0x7c0)&(o!=0x1f)).sum()),a,k,d));new_[fr[0]]=o.tobytes()
lost.sort(reverse=True);print(len(new_),'frames; body pixels cut by the frame box, worst',lost[:5],'median',lost[len(lost)//2][0])
by={}
for i in new_: by.setdefault(i//128,[]).append(i)
for g in by:
    src=(REAL/'Characters'/f'{g:05}.rhc').read_bytes();E=[list(struct.unpack_from('<4I',src,8+16*j)) for j in range(128)];b=bytearray(src[:8+16*128])
    for j,e in enumerate(E):
        i=g*128+j
        if i in new_: assert e[3],i;z_=zlib.compress(new_[i],6)
        elif e[3]: z_=src[e[2]:e[2]+e[3]]
        else: continue
        struct.pack_into('<4I',b,8+16*j,e[0],e[1],len(b),len(z_));b+=z_
    p=T/'Characters'/f'{g:05}.rhc';p.unlink();p.write_bytes(b)
print('files',len(by))
