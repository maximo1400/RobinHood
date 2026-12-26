"""Follow Robin's pose through his frames: track.py ANIM,... ; needs stand0.pt. Writes poses.pt parts."""
import sys,time
from fit import *
out=str(__import__('pathlib').Path(__file__).parent)
s0=torch.load(out+'/stand0.pt');rad,col,cam=s0['rad'],s0['col'],s0['cam']
def sym(rad,col):
    # The two sides alike.
    key=lambda w:tuple(sorted((n[:-1] if n[-1] in 'LR' else n,round(v,3)) for n,v in w.items()))
    g={}
    for i,(w,_,_) in enumerate(B): g.setdefault((key(w),tuple(B[i][2])),[]).append(i)
    rad,col=rad.clone(),col.clone()
    for v in g.values(): rad[v]=rad[v].mean();col[v]=col[v].mean(0)
    return rad,col
rad,col=sym(rad,col)
def lens_of(P):
    l=(P[BA[:,0]]-P[BA[:,1]]).norm(dim=1);g={}
    for i,(a,b) in enumerate(BONES): g.setdefault((a.rstrip('LR'),b.rstrip('LR')) if (a[-1] in 'LR' or b[-1] in 'LR') else (a,b,0),[]).append(i)
    l=l.clone()
    for v in g.values(): l[v]=l[v].mean()
    return l
SL=[I[a+'L'] for a in ('hi','sh')];SR=[I[a+'R'] for a in ('hi','sh')];MID_=[I['pelvis'],I['chest']]
def fit(P,anim,k,lens,n,rigid,lr=.09):
    T,m=load(anim,k);near=near_pixels(m);P=P.clone().requires_grad_();opt=torch.optim.Adam([P],lr=lr);last=[]
    for i in range(n):
        u=i/n;dirs=list(range(i%2,16,2))
        for g in opt.param_groups: g['lr']=lr*(1-.7*u)
        L,l=loss_of(P,rad,col,cam,T,m,lens,dirs,1.-.55*u,2.-1.1*u,near,320)
        # Hips and shoulders level about the spine; hinge joints bend one way; feet on or above the ground.
        mid=((P[SL]+P[SR])/2-P[MID_]-torch.tensor([[0,0,-2.5],[0,0,2.5]])).pow(2).mean()
        (L+rigid*l+.002*mid+.01*(P[[I['toL'],I['toR'],I['anL'],I['anR']],2].clamp(max=0)**2).mean()).backward();opt.step();opt.zero_grad();last.append(L.item())
    return P.detach(),float(np.mean(last[-20:]))
if __name__=='__main__':
    res={};P=s0['P'].clone()
    h=(P[I['hiL']]+P[I['hiR']])/2
    for q,s in ((-1,'L'),(1,'R')): P[I['hi'+s]]=h+torch.tensor([q*3.,0,-1.])
    lens=lens_of(P);l=dict(zip(BONES,range(len(BONES))))
    for s in 'LR': lens[l[('pelvis','hi'+s)]]=3.6;lens[l[('hi'+s,'kn'+s)]]=11.;lens[l[('kn'+s,'an'+s)]]=16.
    lens[l[('hiL','hiR')]]=6.
    stand,e=fit(P,3,0,lens,260,.02);print('stand',e,flush=True);lens=.5*lens+.5*lens_of(stand)
    for job in sys.argv[1:]:
        a=int(job);P=stand;seen={}
        for k,f in enumerate(look.byid[a][0]['frames']):
            if f[0] in seen: res[a,k]=res[a,seen[f[0]]];continue
            seen[f[0]]=k;t=time.time()
            v=res[a,k-1]-res[a,k-2] if k>1 and a==6 else 0
            P,e=fit(P+.7*v,a,k,lens,260 if k==0 else 130,.03);res[a,k]=P;print(a,k,round(e,4),round(time.time()-t,1),flush=True)
    torch.save(dict(res=res,rad=rad,col=col,cam=cam,lens=lens,stand=stand),out+f'/poses_{"_".join(sys.argv[1:])}.pt')
