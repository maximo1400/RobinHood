"""finish_more.py : poses_more_*.pt -> poses_more.npz. Smooths as smooth.py does, keeps smooth.py's bone lengths, hands on the staff, feet still in the idles."""
import numpy as np,torch
from pathlib import Path
import sys;sys.path[:0]=['tools',str(Path(__file__).parent)]
import look
D=Path(__file__).parent;z=dict(np.load(D/'poses.npz'));zs=dict(np.load(D/'poses_s.npz'));N=list(z['names']);I={n:i for i,n in enumerate(N)};ix=lambda *n:[I[x] for x in n]
# The lengths, worked out as smooth.py does
get=lambda a,n:np.array([z[f'{a}_{k}'] for k in range(n)],float)
def cyc(W,keep,half=None):
    F=np.fft.rfft(W,axis=0);F[keep:]=0
    if half: F[half]*=.5
    return np.fft.irfft(F,len(W),axis=0)
al=np.concatenate([cyc(get(6,22),5,4),cyc(get(3,12),2),get(5,2),get(8,2)]);ln=lambda a,b:float(np.median(np.linalg.norm(al[:,I[a]]-al[:,I[b]],axis=1)))
L={p:ln(*p) for p in (('hiL','hiR'),('shL','shR'),('bow0','bow2'),('qu0','qu2'),('head','hatf'))};sym={}
for s in 'LR':
    for a,b in (('hi','kn'),('kn','an'),('an','to'),('sh','el'),('el','wr'),('wr','ha')): sym.setdefault((a,b),[]).append(ln(a+s,b+s))
sym={k:np.mean(v) for k,v in sym.items()};un=lambda v:v/max(np.linalg.norm(v),1e-9)
LIMB=[(p+s,q+s,r+s,t+s) for s in 'LR' for p,q,r,t in (('hi','kn','an','to'),('sh','el','wr','ha'))]
def limb(P,O,h,k,a,t,end=None):
    l1,l2,l3=sym[h[:-1],k[:-1]],sym[k[:-1],a[:-1]],sym[a[:-1],t[:-1]];qd=un(O[I[t]]-O[I[a]]);H=P[I[h]].copy()
    for _ in range(12 if end is not None else 1):
        A=P[I[a]] if end is None else end-qd*l3
        v=A-H;d=np.linalg.norm(v);u=v/d;d2=min(d,(l1+l2)*.997);A=H+u*d2;x=(l1*l1-l2*l2+d2*d2)/(2*d2);r=max(l1*l1-x*x,0)**.5;n=O[I[k]]-H;n=n-u*n.dot(u)
        if h[:2]=='hi':  # a knee never bends back: turn it forward
            fw=np.cross([0,0,1.],P[I['hiR']]-P[I['hiL']]);fw=un(fw-u*fw.dot(u));c=n.dot(fw)
            if c<0: n=n-2*fw*c
        n=un(n)
        if end is None: break
        qd=un(end-A)
    P[I[k]]=H+u*x+n*r;P[I[a]]=A;P[I[t]]=A+qd*l3
def fix(P,hold=()):
    P=P.copy()
    for a,b in (('hiL','hiR'),('shL','shR'),('bow0','bow2')): c=(P[I[a]]+P[I[b]])/2;u=un(P[I[b]]-P[I[a]]);P[I[a]],P[I[b]]=c-u*L[a,b]/2,c+u*L[a,b]/2
    P[I['bow1']]=(P[I['bow0']]+P[I['bow2']])/2;O=P.copy()
    for l in LIMB: limb(P,O,*l)
    for s in hold:
        c,u=P[I['bow1']],un(P[I['bow2']]-P[I['bow0']]);h=P[I['ha'+s]];limb(P,O,*[n for n in LIMB if n[0]=='sh'+s][0],end=c+u*(h-c).dot(u))
    return P
# Every bank id's fitted pose
raw={}
for p in ('idle','swing','run','ends','arms'):
    f=D/f'poses_more_{p}.pt'
    if f.exists(): raw.update({i:v.numpy().astype(float) for i,v in torch.load(f)['res'].items()})
ids={a:[f[0] for f in look.byid[a][8]['frames']] for a in (0,1,2,4,134,9,10,11,12,7,50,51,3,5,6,8)}
old={i:zs[f'{a}_{k}'].astype(float) for a in (8,5,3,6) for k,i in enumerate(ids[a])};out=dict(old);say=lambda n,a,b:print(n,'smoothing moved mean/max px',np.abs(a-b).mean().round(3),np.abs(a-b).max().round(2),N[np.abs(a-b).max((0,2)).argmax()])
if 287311 in raw:
    r=np.array([raw[287296+k] for k in range(16)]);F=np.abs(np.fft.rfft(r,axis=0)).mean((1,2))/16;print('run harmonics',F.round(3));w=cyc(r,6,5);ft=ix('anL','anR','toL','toR');w[:,ft]=cyc(r,8,7)[:,ft];say('run',r,w);e=np.linalg.norm(r-w,axis=2);print('  toes, ankles, hands moved',{n:e[:,I[n]].round(1).tolist() for n in ('toR','toL','anR','anL','haL','haR')})
    for k in range(16): out[287296+k]=fix(w[k])
def light(seq,ends,c=.2):
    v=[out.get(ends[0],raw.get(ends[0]))]+[raw[i] for i in seq]+[out.get(ends[1],raw.get(ends[1]))];v=np.array(v);s=v.copy();s[1:-1]=c*v[:-2]+(1-2*c)*v[1:-1]+c*v[2:];return s[1:-1]
if 287321 in raw:
    for i in (292976,287295): out[i]=fix(raw[i])
    a=list(range(287312,287316));s=light(a,(287296,286753),.1);say('run to walk',s,np.array([raw[i] for i in a]));[out.__setitem__(i,fix(p)) for i,p in zip(a,s)]
    a=list(range(287316,287322));s=np.array([raw[i] for i in a]);s[1:-1]=light(a[1:-1],(a[0],a[-1]),.1);say('stop',s,np.array([raw[i] for i in a]));[out.__setitem__(i,fix(p)) for i,p in zip(a,s)]
if 286742 in raw:
    a=[286735,286736,286737,286738,286739,286740,286741,286742];V={i:raw[i].copy() for i in a};nb={286735:(286736,286736),286736:(286735,286737),286737:(286736,286738,286740),286738:(286737,286739),286739:(286738,286738),286740:(286737,286741),286741:(286740,286742),286742:(286741,286741)}
    S={i:.5*V[i]+.5*np.mean([V[j] for j in nb[i]],0) for i in a};v=np.array([V[i] for i in a]);say('idle',v,np.array([S[i] for i in a]));f=ix('anL','toL','anR','toR','bow0','bow1','bow2')
    print('idle: feet and staff range before',np.ptp(v[:,f],0).max(1).round(2));m=v[:,f].mean(0);print('feet z',m[:4,2].round(2),'stand',old[286746][f[:4],2].round(2))
    c=(m[4]+m[6])/2;u=un(m[6]-m[4]);lo=c-u*L['bow0','bow2']/2;print('staff foot z before',lo[2].round(2));lo=lo+u*(.3-lo[2])/u[2];m[4],m[6]=lo,lo+u*L['bow0','bow2'];m[5]=(m[4]+m[6])/2
    for i in a:
        S[i][f]=m
        # Neither hip higher than its leg reaches
        for _ in range(9):
            for q in 'LR':
                short=np.linalg.norm(S[i][I['hi'+q]]-S[i][I['an'+q]])-(sym['hi','kn']+sym['kn','an'])*.995
                if short>0: S[i][I['hi'+q],2]-=short;S[i][I['pelvis'],2]-=short/2
        out[i]=fix(S[i],'L')
if 286777 in raw:
    # Which hands hold the staff: the fit was as good with them on it as without. Nothing smoothed here.
    H={286773:'',286774:'R',286775:'R',286776:'LR',286777:'L'}
    for i,h in H.items():
        (P,mid,u,e),=torch.load(D/f"staff_more_{i}_{''.join('ha'+s for s in h)}.pt");P=P.numpy().astype(float);mid,u=mid.numpy(),u.numpy()
        P[I['bow0']],P[I['bow2']]=mid-u*L['bow0','bow2']/2,mid+u*L['bow0','bow2']/2;out[i]=fix(P,h)
o=dict(names=z['names'],cam=z['cam']);miss=[]
for a in (0,1,2,4,134,9,10,11,12,7,50,51):
    for k,i in enumerate(ids[a]):
        if i in out: o[f'{a}_{k}']=out[i]
        else: miss.append((a,k,i))
np.savez(D/'poses_more.npz',**o);print(len(o)-2,'poses; missing',miss)
