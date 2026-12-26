"""Robin as a jointed figure (bones of fixed length, any orientation) fitted to the 16 views. Many starts at once.
fk.py PART FRAME,.. : see jobs in run.py"""
import sys,time,json
from pathlib import Path
W_=Path(__file__).parent;R_=W_.parent;sys.path[:0]=['tools',str(R_)]
import numpy as np,torch
import look
from fit import B,W,N,I,near_pixels
torch.set_num_threads(2)
T_=lambda a:torch.tensor(np.asarray(a)).float()
q=torch.load(R_/'poses_6.pt');rad1,col1,cam=q['rad'],q['col'],q['cam'];Z=np.load(R_/'poses_all.npz')
un=lambda v:v/v.norm(dim=-1,keepdim=True).clamp(min=1e-6)
cr=lambda a,b:torch.linalg.cross(a,b,dim=-1);dt=lambda a,b:(a*b).sum(-1)
GW,OX,OY=170,85,118;grid=torch.stack(torch.meshgrid(torch.arange(GW)+.5-OX,torch.arange(GW)+.5-OY,indexing='xy'),-1).float().reshape(-1,2);BG=torch.tensor([.62,.1,.62])
ID={}
for a in [35,34,36,37,38,39,19,20,21,22,23,24,31,32,33,25,26,27,28,29,30,97,98,99,127,128,129,130,131,132,133,49,44,45]:
    for k,f in enumerate(look.byid[a][8]['frames']): ID.setdefault(f[0],(a,k))
SOLVED={}
for k in Z.files:
    if '_' in k: a,f=map(int,k.split('_'));SOLVED.setdefault(look.byid[a][8]['frames'][f][0],k)
bank=lambda a,k:look.byid[a][8]['frames'][k][0]
_c={}
def load(a,k):
    if (a,k) not in _c:
        V=np.stack([look.cell(look.byid[a][d]['frames'][k],150-OX,150-OY,GW,GW)[0] for d in range(16)]);m=T_(V[...,3]==255);T=T_(V[...,:3]/255.)*m[...,None]+BG*(1-m[...,None])
        _c[a,k]=T.reshape(16,-1,3),m.reshape(16,-1),near_pixels(m)
    return _c[a,k]
# ---- the figure
L=dict(hip=5.27,sh=13.91,th=10.01,sn=18.26,ft=6.13,ua=7.75,fa=7.84,hd=3.8,staff=65.28)
A0,B0=5.,10.06;PEL=T_([.2,-.2,2.2]);CH=T_([-.1,.2,-2.3]);NK=T_([.2,.3,6.4]);HD0=T_([.2,3.3,7.2])
QU=T_([[-4.85,.85,-11.1],[5.5,-3.3,4.],[8.5,-3.4,8.1]])
# the head's own frame, level when he looks level: turned so that the standing pose's hat is what model.py draws
ph=np.radians(31.);ca,sa=np.cos(ph),np.sin(ph);HL=T_([[0,5.8,0],[0,2.0,4.64],[0,-8.8,-2.7],[1.1,3.6,1.7],[4.1,.8,8.35]])
HL=torch.stack([HL[:,0],HL[:,1]*float(ca)-HL[:,2]*float(sa),HL[:,1]*float(sa)+HL[:,2]*float(ca)],1);HN=['hatf','hatt','hatb','fe0','fe1']
LIMBS=['thL','snL','ftL','thR','snR','ftR','uaL','faL','hdL','uaR','faR','hdR']
SL=dict(root=slice(0,3),pel=slice(3,9),che=slice(9,15),hea=slice(15,21),limb=slice(21,57),sp=slice(57,58),hof=slice(58,61),sm=slice(61,64),su=slice(64,67));NP=67
def frame6(v):
    x=un(v[...,:3]);z=v[...,3:];z=un(z-x*dt(z,x)[...,None]);return torch.stack([x,cr(z,x),z],-1)   # columns: right, forward, up
def joints(p):
    S=p.shape[0];g=lambda n:p[:,SL[n]];Rp,Rc,Rh=frame6(g('pel')),frame6(g('che')),frame6(g('hea'));l=un(g('limb').reshape(S,12,3));o={}
    h=g('root');k=1+g('sp')*.1;s=h+(Rp[...,2]*A0+Rc[...,2]*B0)*k;mul=lambda R,v:torch.einsum('sij,j->si',R,v) if v.dim()==1 else torch.einsum('sij,sj->si',R,v)
    o['pelvis']=h+mul(Rp,PEL);o['chest']=s+mul(Rc,CH);o['neck']=s+mul(Rc,NK);o['head']=s+mul(Rc,HD0+g('hof'))
    for q,c in ((-1,'L'),(1,'R')):
        i=0 if c=='L' else 3
        o['hi'+c]=h+Rp[...,0]*q*L['hip']/2;o['kn'+c]=o['hi'+c]+l[:,i]*L['th'];o['an'+c]=o['kn'+c]+l[:,i+1]*L['sn'];o['to'+c]=o['an'+c]+l[:,i+2]*L['ft']
        o['sh'+c]=s+Rc[...,0]*q*L['sh']/2;o['el'+c]=o['sh'+c]+l[:,i+6]*L['ua'];o['wr'+c]=o['el'+c]+l[:,i+7]*L['fa'];o['ha'+c]=o['wr'+c]+l[:,i+8]*L['hd']
    for i,n in enumerate(HN): o[n]=o['head']+mul(Rh,HL[i])
    u=un(g('su'));m=s+mul(Rc,g('sm'));o['bow0']=m-u*L['staff']/2;o['bow2']=m+u*L['staff']/2;o['bow1']=m
    for i in range(3): o[f'qu{i}']=s+mul(Rc,QU[i])
    return torch.stack([o[n] for n in N],1),(Rp,Rc,Rh,l)
def params(J,head=None):
    """Joints (one pose, array in the order of N) to parameters."""
    J=T_(J);g=lambda n:J[I[n]];h=(g('hiL')+g('hiR'))/2;s=(g('shL')+g('shR'))/2;sp=un(s-h);p=torch.zeros(NP);p[SL['root']]=h
    p[3:6]=un(g('hiR')-g('hiL'));p[6:9]=sp;p[9:12]=un(g('shR')-g('shL'));p[12:15]=sp;Rc=frame6(p[None,9:15])[0]
    f=un(g('hatf')-g('head'));u=g('hatt')-g('head');x=un(cr(f,u));z=cr(x,f);z=z*float(ca)-(-f)*float(sa)*1.  # turn back by ph
    f2=un(f*float(ca)-cr(x,f)*float(sa));p[15:18]=x;p[18:21]=cr(x,f2)
    for i,(a,b) in enumerate([(a+c,b+c) for a,b,c in (('hi','kn','L'),('kn','an','L'),('an','to','L'),('hi','kn','R'),('kn','an','R'),('an','to','R'),('sh','el','L'),('el','wr','L'),('wr','ha','L'),('sh','el','R'),('el','wr','R'),('wr','ha','R'))]): p[21+3*i:24+3*i]=un(g(b)-g(a))
    p[SL['hof']]=Rc.T@(g('head')-s)-HD0;p[SL['sm']]=Rc.T@((g('bow0')+g('bow2'))/2-s);p[SL['su']]=un(g('bow2')-g('bow0'));return p
# ---- blobs
body=[i for i,(w,_,_) in enumerate(B) if not any('bow' in n for n in w)];NS,NB=30,22
WB=W[body];rad=torch.cat([rad1[body],torch.full((NS,),.85),torch.full((NB,),.5)]);col=torch.cat([col1[body],T_([[.68,.52,.35]]).repeat(NS,1),T_([[.47,.30,.16]]).repeat(NB,1)])
CTL=np.array([(-8.6,1.8,12),(-6.6,-2.2,9.),(-2.2,-5.1,1.),(1.6,-5.2,-6.5),(5.2,-5.2,-13.5),(9.2,-3.7,-21.5),(11.,-2.,-26)]);BT=T_(np.stack([np.interp(np.linspace(0,6,NB),range(7),CTL[:,c]) for c in range(3)],1))
tt=torch.linspace(-.5,.5,NS)[None,:,None]*L['staff']
def blobs(J):
    g=lambda n:J[:,I[n]];cx=un(g('shR')-g('shL'));ch=(g('shL')+g('shR'))/2;sp=un(ch-(g('hiL')+g('hiR'))/2);cy=un(cr(sp,cx));u=un(g('bow2')-g('bow0'))
    return torch.cat([torch.einsum('bn,snc->sbc',WB,J),g('bow1')[:,None]+tt*u[:,None],ch[:,None]+torch.einsum('bi,sic->sbc',BT,torch.stack([cx,cy,sp],1))],1)
TH=torch.arange(16)*np.pi/8;CO,SI=torch.cos(TH).float(),torch.sin(TH).float();sc,cc=torch.sin(cam[0]),torch.cos(cam[0])
def proj(C,d):   # C s,b,3 ; d list -> s,k,b
    c,s=CO[d][None,:,None],SI[d][None,:,None];x=C[:,None,:,0]*c+C[:,None,:,1]*s;y=-C[:,None,:,0]*s+C[:,None,:,1]*c;z=C[:,None,:,2]
    return x+cam[1],-(y*sc+z*cc)+cam[2],-y*cc+z*sc
KN=14
def image(J,d,pick,tau,gam):   # pick k,n -> s,k,n,3 and coverage; only the nearest blobs of a pixel count
    X,Y,Zn=proj(blobs(J),d);p=grid[pick][None,:,:,None];S,K,Nb=X.shape
    with torch.no_grad(): D=((p[...,0]-X[:,:,None])**2+(p[...,1]-Y[:,:,None])**2);D=D.sqrt_().sub_(rad);ix=D.topk(KN,-1,largest=False,sorted=False)[1]   # s,k,n,KN
    fl=(ix+(torch.arange(S*K).view(S,K,1,1)*Nb)).view(-1);tk=lambda v:v.reshape(-1)[fl].view(ix.shape);X,Y,Zn=tk(X),tk(Y),tk(Zn);r=rad[ix]
    D2=(p[...,0]-X)**2+(p[...,1]-Y)**2+1e-4;e=(r-D2.sqrt())/tau;ls=torch.nn.functional.logsigmoid(-e);h=(r**2-D2).clamp(min=0).add(1e-3).sqrt()
    w=torch.softmax((Zn+h)/gam+5*torch.nn.functional.logsigmoid(e+1.5),-1);A=1-torch.exp(ls.sum(-1))
    return (w[...,None]*col[ix]).sum(-2)*A[...,None]+BG*(1-A[...,None]),A
def loss(J,fr,d,n,tau,gam,fixed=False):
    T,m,near=load(*fr);G=torch.Generator().manual_seed(0) if fixed else None
    pick=torch.stack([near[k][torch.randint(len(near[k]),(n,),generator=G)] for k in d]);dd=torch.tensor(d);im,A=image(J,dd,pick,tau,gam)
    return ((im-T[dd[:,None],pick]).abs().mean(-1)+(A-m[dd[:,None],pick])**2).mean((1,2))
relu=lambda v:v.clamp(min=0)
def natural(p,F):
    Rp,Rc,Rh,l=F;x,cx=Rp[...,0],Rc[...,0];o=0
    for i in (0,3):
        t,s,f=l[:,i],l[:,i+1],l[:,i+2];q=-1 if i==0 else 1
        o=o+relu(dt(cr(t,s),x)-.02)**2*6                       # knees bend one way
        o=o+relu(-.55-dt(t,s))**2*3                            # and not right through
        xs=un(x-s*dt(x,s)[:,None]);fw=cr(xs,s);o=o+relu(.45-dt(f,fw))**2*2+relu(dt(f,s)-.75)**2*3+relu(-.45-dt(f,s))**2*3
        o=o+relu(-.35-q*dt(t,x))**2*3+relu(q*dt(t,x)-.75)**2+relu(dt(t,Rp[...,2])-.8)**2*2+relu(dt(t,-Rp[...,1])-.6)**2*3
        u,f,h=l[:,i+6],l[:,i+7],l[:,i+8];o=o+relu(-.3-dt(cr(u,f),cx))**2*.5+relu(-.75-dt(u,f))**2*3+relu(.75-dt(f,h))**2*4+relu(-.5-q*dt(u,cx))**2*3+relu(dt(u,-Rc[...,1])-.75)**2*2
        # no arm through the breast
    o=o+relu(.6-dt(Rp[...,2],Rc[...,2]))**2*4+relu(.7-dt(x,cx))**2*4
    o=o+relu(.6-dt(Rh[...,2],Rc[...,2]))**2*4+relu(.35-dt(Rh[...,1],Rc[...,1]))**2*4+relu(.7-dt(Rh[...,0],cx)-.35*relu(.8-dt(Rh[...,1],Rc[...,1])))**2
    o=o+p[:,57]**2*.6+(p[:,SL['hof']]**2).sum(1)*.03
    return o
SM0,SU0=None,None
def fit(P,fr,n,lr=1.,dirs=range(16),px=300,hold='',staff=None,keep=None,kw=0.,tau=(1.,.45),gam=(2.,.8),wn=.03,ks=0.,dk=2,floor=0.):
    """P: S starts. staff: (mid, dir) in space held by weight ks. Returns the poses and their final losses."""
    P=P.clone();lrs=torch.full((NP,),.035)*lr;lrs[SL['root']]=.16*lr;lrs[SL['sp']]=.1*lr;lrs[SL['hof']]=.05*lr;lrs[SL['sm']]=.1*lr;lrs[SL['su']]=.012*lr
    P=(P/lrs).requires_grad_();opt=torch.optim.Adam([P],lr=1.);dirs=list(dirs)
    for i in range(n):
        t=i/n
        for g in opt.param_groups: g['lr']=1-.8*t
        p=P*lrs;J,F=joints(p);e=loss(J,fr,dirs[i%dk::dk],px,tau[0]+(tau[1]-tau[0])*t,gam[0]+(gam[1]-gam[0])*t)+wn*natural(p,F)
        for h in hold:
            v=J[:,I['ha'+h]]-J[:,I['bow1']];u=un(p[:,SL['su']]);e=e+.004*((v-u*dt(v,u)[:,None])**2).sum(1)
        if staff is not None: e=e+ks*(((J[:,I['bow1']]-staff[0])**2).sum(1)*.01+(1-dt(un(p[:,SL['su']]),staff[1])))
        if floor: e=e+floor*sum(relu(-.5-J[:,I[n],2])**2 for n in ('toL','toR','anL','anR'))
        if keep is not None: e=e+kw*((J-keep)**2).mean((1,2))
        e.sum().backward();opt.step();opt.zero_grad()
    P=(P*lrs).detach();return P,score(P,fr,dirs)
def score(P,fr,dirs=range(16),n=900):
    o=[]
    with torch.no_grad():
        for p in P.split(8): J,F=joints(p);o.append(loss(J,fr,list(dirs),n,.4,.8,True)+.03*natural(p,F))
    return torch.cat(o)
def quick(P,fr,dirs=range(16),n=70,tau=1.,gam=1.5):
    o=[]
    with torch.no_grad():
        for p in P.split(48): J,F=joints(p);o.append(loss(J,fr,list(dirs)[::3],n,tau,gam,True)+.03*natural(p,F))
    return torch.cat(o)
def centre(fr,dirs=range(16)):
    """The middle of the coloured figure in space, wood left out: from its middle in each view."""
    T,m,_=load(*fr);d=list(dirs);c=T[d];on=m[d]*1.;g=((c[...,1]>c[...,0]*1.03)&(c[...,1]>.12)).float()*on;xy=torch.stack([(grid*v[:,None]).sum(0)/v.sum() for v in g]);M=[];b=[]
    for k,t in enumerate(d): M+=[[CO[t],SI[t],0],[SI[t]*sc,-CO[t]*sc,-cc]];b+=[xy[k,0]-cam[1],xy[k,1]-cam[2]]
    return torch.linalg.lstsq(torch.tensor(M),torch.tensor(b)[:,None]).solution[:,0]
def turn(P,ang,ax=0):
    """The whole figure turned about its hips: ax 0 tips forward (+), 2 turns."""
    c,s=float(np.cos(ang)),float(np.sin(ang));M=T_([[1,0,0],[0,c,s],[0,-s,c]] if ax==0 else [[c,s,0],[-s,c,0],[0,0,1]]);P=P.clone()
    for a in list(range(3,57,3))+[64]: P[:,a:a+3]=P[:,a:a+3]@M.T
    return P
def mirror_legs(P):
    P=P.clone();x=un(P[:,3:6]);f=lambda v:v-2*x*dt(v,x)[:,None];o=P.clone()
    for a in range(3): P[:,21+3*a:24+3*a]=f(o[:,30+3*a:33+3*a]);P[:,30+3*a:33+3*a]=f(o[:,21+3*a:24+3*a])
    return P
def randlimb(P,k,n,gen):
    """P[0] with limb k (0 left leg, 1 right leg, 2 left arm, 3 right arm) put n other ways."""
    Q=P[:1].repeat(n,1);Rp,Rc=frame6(P[:1,3:9])[0],frame6(P[:1,9:15])[0];r=lambda s:torch.randn(n,3,generator=gen)*s
    if k<2:
        t=un(un(torch.rand(n,1,generator=gen)*T_([[0,1.6,0]])+T_([[0,-.4,-1.]]))+r(.3));b=torch.rand(n,1,generator=gen)*2.2;x=T_([[1.,0,0]]);bk=un(cr(t,x.expand(n,3)));s=un(t*torch.cos(b)+bk*torch.sin(b));f=un(-bk+.3*s+r(.15))
        for j,v in enumerate((t,s,f)): Q[:,21+9*k+3*j:24+9*k+3*j]=v@Rp.T
    else:
        q=-1. if k==2 else 1.;u=un(r(1.)+T_([[q*.3,.2,0]]));f=un(r(1.)+T_([[-q*.2,.6,.0]]));a=39+9*(k-2)
        for j,v in enumerate((u,f,f)): Q[:,a+3*j:a+3+3*j]=v@Rc.T
        if n>40:   # some as the other arm holds itself
            o=39+48-a;v=P[0,o:o+9].view(3,3)@Rc*T_([-1.,1,1]);w=un(v[None]+torch.randn(20,3,3,generator=gen)*.35);w[0]=v;Q[:20,a:a+9]=(w@Rc.T).reshape(20,9)
    return Q
def solve(fr,starts,n1=110,n2=200,tops=8,dirs=range(16),log=True,limb=2,hold='',**kw):
    """The best of many starts, then other ways of holding each limb."""
    t0=time.time();gen=torch.Generator().manual_seed(1);e=quick(starts,fr,dirs);o=e.argsort();ch=[]
    for i in o.tolist():   # unlike one another
        if all((joints(starts[i:i+1])[0]-joints(starts[j:j+1])[0]).norm(dim=-1).max()>5 for j in ch): ch.append(i)
        if len(ch)==tops: break
    P,s=fit(starts[ch],fr,n1,dirs=dirs,px=130,dk=4,lr=1.3,hold=hold,**kw);k=s.argsort();first=s[k[0]].item();b=P[k[:2]]
    for r in range(limb):
        c=[b[:1]]
        for a in range(4):
            Q=randlimb(b,a,160,gen);v=quick(Q,fr,dirs,tau=.7);c.append(Q[v.argsort()[:2]])
        P,s=fit(torch.cat([b[1:2]]+c),fr,80,dirs=dirs,px=130,dk=4,lr=.9,hold=hold,**kw);k=s.argsort();b=P[k[:2]]
    P,s=fit(b,fr,n2,dirs=dirs,px=380,lr=.6,hold=hold,**kw);k=s.argsort();sep=(joints(P)[0][0]-joints(P)[0][1]).norm(dim=-1)
    if log: print(fr,'starts from',ch[:3],round(first,4),'->',[round(v,4) for v in s[k].tolist()],'2nd differs',N[int(sep.argmax())],round(sep.max().item(),1),round(time.time()-t0,1),flush=True)
    return P[k[0]],s[k[0]].item()
BANK=[(k,params(Z[k])) for k in sorted(SOLVED.values())]
OK=T_(np.array([p.numpy() for _,p in BANK if abs(p[SL['sm']][2]+5)<4]));STAND=params(Z['3_0'])   # staff on the back
def stick(fr,n=6000):
    """The staff's middle and direction, from its colour alone (after track_more.py)."""
    from scipy.ndimage import distance_transform_edt as edt
    torch.manual_seed(1);T,m,_=load(*fr);c=T.numpy().reshape(16,GW,GW,3);v=c.max(-1);r,g,b=c[...,0],c[...,1],c[...,2];on=m.numpy().reshape(16,GW,GW)>0
    wood=on&(v>.25)&(r>g*1.13)&(r<g*1.75)&(g>b*1.12)&(r<b*2.9);ds=np.stack([np.minimum(edt(~w),4)/4 for w in wood]);bod=np.stack([np.minimum(edt(~w)/3,1) for w in on])
    Q=np.maximum(np.minimum(ds,.45),bod);Q=T_(np.where(ds<Q,ds,Q));t=torch.linspace(-.49,.49,48)[None,:,None]*L['staff'];al=torch.arange(16);C0=centre(fr)
    def sc_(M,U):
        with torch.no_grad(): X,Y,_=proj(M[:,None]+t*un(U)[:,None],al);ix=(X+OX).floor().long().clamp(0,GW-1);iy=(Y+OY).floor().long().clamp(0,GW-1);return Q[al[None,:,None],iy,ix].mean((1,2))
    M=torch.randn(n,3)*T_([14.,14.,10.])+C0;U=torch.randn(n,3);s=torch.cat([sc_(M[i:i+500],U[i:i+500]) for i in range(0,n,500)]);k=s.argsort()[:40];M,U,s=M[k],un(U[k]),s[k];sg=1.
    for _ in range(60):
        M2=M.repeat(12,1)+torch.randn(480,3)*3*sg;U2=U.repeat(12,1)+torch.randn(480,3)*.2*sg;S=torch.cat([s,sc_(M2,U2)]);M2=torch.cat([M,M2]);U2=torch.cat([U,U2]);j=S.reshape(13,-1).argmin(0)*40+torch.arange(40);M,U,s=M2[j],un(U2[j]),S[j];sg*=.94
    b=s.argmin();return M[b],U[b],float(s[b])
def put_stick(P,M,U):
    """Every start takes this staff in hand, whichever end up is nearer its own."""
    P=P.clone();J,F=joints(P);s=(J[:,I['shL']]+J[:,I['shR']])/2;P[:,SL['sm']]=torch.einsum('sji,sj->si',F[1],M-s);P[:,SL['su']]=U;return P
