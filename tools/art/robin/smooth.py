"""smooth.py : poses.npz -> poses_s.npz. Follows time smoothly and keeps bones their length."""
import numpy as np
from pathlib import Path
D=Path(__file__).parent;z=dict(np.load(D/'poses.npz'));N=list(z['names']);I={n:i for i,n in enumerate(N)}
def get(a): 
    k=0;o=[]
    while f'{a}_{k}' in z: o.append(z[f'{a}_{k}']);k+=1
    return np.array(o,float)
W,S,A5,A8=get(6),get(3),get(5),get(8);print(W.shape,S.shape,A5.shape,A8.shape)
F=np.fft.rfft(W,axis=0);amp=np.abs(F).mean((1,2));print('harmonics',amp[:8].round(2))
F[5:]=0;F[4]*=.5;w=np.fft.irfft(F,len(W),axis=0);print('jitter removed, mean/max px',np.abs(w-W).mean().round(3),np.abs(w-W).max().round(2),N[np.abs(w-W).max((0,2)).argmax()])
Fs=np.fft.rfft(S,axis=0);Fs[2:]=0;s=np.fft.irfft(Fs,len(S),axis=0);print('stand range',np.ptp(S,0).max().round(2),np.ptp(s,0).max().round(2))
T=[('hiL','knL'),('knL','anL'),('anL','toL'),('hiR','knR'),('knR','anR'),('anR','toR'),('shL','elL'),('elL','wrL'),('wrL','haL'),('shR','elR'),('elR','wrR'),('wrR','haR')]
R=T+[('bow0','bow2'),('qu0','qu2'),('head','hatf'),('hiL','hiR'),('shL','shR')]
al=np.concatenate([w,s,A5,A8]);L={}
for a,b in R: 
    l=np.linalg.norm(al[:,I[a]]-al[:,I[b]],axis=1);L[a,b]=np.median(l);print(a,b,l.min().round(1),np.median(l).round(1),l.max().round(1))
sym={}
for (a,b),l in L.items(): sym.setdefault((a.rstrip('LR'),b.rstrip('LR')),[]).append(l)
def fix(P):
    P=P.copy();O=P.copy()
    for a,b in (('hiL','hiR'),('shL','shR'),('bow0','bow2')):
        c=(P[I[a]]+P[I[b]])/2;u=P[I[b]]-P[I[a]];u/=np.linalg.norm(u);P[I[a]],P[I[b]]=c-u*L[a,b]/2,c+u*L[a,b]/2
    for h,k,a,t in (('hiL','knL','anL','toL'),('hiR','knR','anR','toR'),('shL','elL','wrL','haL'),('shR','elR','wrR','haR')):
        l1=np.mean(sym[h[:-1],k[:-1]]);l2=np.mean(sym[k[:-1],a[:-1]]);l3=np.mean(sym[a[:-1],t[:-1]])
        H,A=P[I[h]],P[I[a]];v=A-H;d=np.linalg.norm(v);u=v/d;d2=min(d,(l1+l2)*.997);A=H+u*d2
        x=(l1*l1-l2*l2+d2*d2)/(2*d2);r=max(l1*l1-x*x,0)**.5;n=O[I[k]]-H;n-=u*n.dot(u);n/=max(np.linalg.norm(n),1e-6)
        q=O[I[t]]-O[I[a]];q/=np.linalg.norm(q);P[I[k]]=H+u*x+n*r;P[I[a]]=A;P[I[t]]=A+q*l3
    return P
o=dict(names=z['names'],cam=z['cam'])
for a,V in ((6,w),(3,s),(5,A5),(8,A8)):
    for k,P in enumerate(V): o[f'{a}_{k}']=fix(P)
fx=np.array([o[f'6_{k}'] for k in range(22)]);print('moved by bone fix',np.abs(fx-w).max().round(2));print('ankle z L',fx[:,I['anL'],2].round(1));print('knee side bend',fx[:,I['knL'],1].round(1))
np.savez(D/'poses_s.npz',**o)
