"""Robin's fidgets and running. track_more.py lines | idle | swing | run | ends ; writes poses_more_<part>.pt with one pose for each bank id.
As track.py, but the staff is a straight stick of its own length found from its pixels first, the bow on his back is drawn too, and the cell is big enough for the swing."""
import sys,time
from fit import *
torch.set_num_threads(3);torch.manual_seed(1);np.random.seed(1)
D=__import__('pathlib').Path(__file__).parent
q=torch.load(D/'poses_6.pt');rad1,col1,cam=q['rad'],q['col'],q['cam']
Z=dict(np.load(D/'poses.npz'));ZS=dict(np.load(D/'poses_s.npz'));T_=lambda a:torch.tensor(np.asarray(a)).float()
GW=130;grid=torch.stack(torch.meshgrid(torch.arange(GW)+.5-65,torch.arange(GW)+.5-90,indexing='xy'),-1).float()
ID={};SHOW={}  # bank id in direction 8 -> (anim, frame)
for a in (3,5,6,8,0,1,2,4,134,9,10,11,12): 
    for k,f in enumerate(look.byid[a][8]['frames']): ID.setdefault(f[0],(a,k))
DONE={i:v for i,v in ID.items() if v[0] in (3,5,6,8)}
IDLE=[286737,286738,286739,286736,286735,286740,286741,286742];SWING=[286777,286776,286775,286774,286773]
RUN=[287296+k for k in range(16)];TOWALK=[287312,287313,287314,287315];STOP=[287316+k for k in range(6)]
STAFF=float(np.linalg.norm(ZS['6_0'][I['bow0']]-ZS['6_0'][I['bow2']]))
# Bone lengths: those smooth.py used
al=np.concatenate([np.array([Z[f'{a}_{k}'] for k in range(n)]) for a,n in ((6,22),(3,12),(5,2),(8,2))])
s_=np.array([ZS[f'6_{k}'] for k in range(22)])
def med(a,b,v=al): return float(np.median(np.linalg.norm(v[:,I[a]]-v[:,I[b]],axis=1)))
lens=torch.tensor([med(a,b,s_) for a,b in BONES]).float()
free=[i for i,(a,b) in enumerate(BONES) if 'bow' in a or 'bow' in b];use=torch.ones(len(BONES));use[free]=0
for i,(a,b) in enumerate(BONES):
    if (a[:2],b[:2]) in (('qu','pe'),('ch','qu'),('pe','hi'),('ch','sh'),('hi','hi'),('ne','ha'),('ch','ne'),('pe','ch'),('ne','he')): use[i]=.5
def load2(i):
    a,k=ID[i];V=np.stack([look.cell(look.byid[a][d]['frames'][k],85,60,GW,GW)[0] for d in range(16)])
    m=torch.tensor(V[...,3]==255).float();return torch.tensor(V[...,:3]/255.).float()*m[...,None]+BG*(1-m[...,None]),m
# Blobs: the body's of fit.py, a dense straight staff, the bow of model.py
body=[i for i,(w,_,_) in enumerate(B) if not any('bow' in n for n in w)];NS,NB=34,26
WB=W[body];rad=torch.cat([rad1[body],torch.full((NS,),.85),torch.full((NB,),.5)]);WC=col1[[i for i in range(len(B)) if i not in body]].mean(0)
col=torch.cat([col1[body],torch.tensor([[.68,.52,.35]]).repeat(NS,1),torch.tensor([[.47,.30,.16]]).repeat(NB,1)])
CTL=torch.tensor([(-8.6,1.8,12),(-6.6,-2.2,9.),(-2.2,-5.1,1.),(1.6,-5.2,-6.5),(5.2,-5.2,-13.5),(9.2,-3.7,-21.5),(11.,-2.,-26)])
BT=torch.tensor(np.stack([np.interp(np.linspace(0,6,NB),range(7),CTL[:,c].numpy()) for c in range(3)],1)).float();un=lambda v:v/v.norm().clamp(min=1e-6)
def blobs(P,mid,u):
    t=torch.linspace(-.5,.5,NS)[:,None]*STAFF;cx=un(P[I['shR']]-P[I['shL']]);ch=(P[I['shL']]+P[I['shR']])/2;hips=(P[I['hiL']]+P[I['hiR']])/2
    sp=un(ch-hips);cy=un(torch.linalg.cross(sp,cx));return torch.cat([WB@P,mid+t*un(u),ch+BT@torch.stack([cx,cy,sp])])
def proj(C,d):
    s,c=torch.sin(cam[0]),torch.cos(cam[0]);t=d*np.pi/8;x=C[...,0]*np.cos(t)+C[...,1]*np.sin(t);y=-C[...,0]*np.sin(t)+C[...,1]*np.cos(t)
    return x+cam[1],-(y*s+C[...,2]*c)+cam[2],-y*c+C[...,2]*s
def render2(P,mid,u,dirs,tau,gam,pick=None):
    C=blobs(P,mid,u);out=[];ms=[];qq=grid.reshape(-1,2);r=rad[:,None]
    for k,d in enumerate(dirs):
        X,Y,Zn=proj(C,d);p=qq if pick is None else qq[pick[k]];D2=(p[None,:,0]-X[:,None])**2+(p[None,:,1]-Y[:,None])**2+1e-4;e=(r-D2.sqrt())/tau
        a=torch.sigmoid(e);h=(r**2-D2).clamp(min=0).add(1e-3).sqrt();w=torch.softmax((Zn[:,None]+h)/gam+5*torch.nn.functional.logsigmoid(e+1.5),0);A=1-torch.exp(torch.log(1-a*.995).sum(0))
        out.append((w.T@col)*A[:,None]+BG*(1-A[:,None]));ms.append(A)
    return torch.stack(out),torch.stack(ms)
def loss2(P,mid,u,T,m,dirs,tau,gam,near,n):
    pick=[near[d][torch.randint(len(near[d]),(n,))] for d in dirs] if n else [near[d] for d in dirs]
    if n: im,A=render2(P,mid,u,dirs,tau,gam,pick);t=torch.stack([T[d].reshape(-1,3)[p] for d,p in zip(dirs,pick)]);mm=torch.stack([m[d].reshape(-1)[p] for d,p in zip(dirs,pick)]);return (im-t).abs().mean()+((A-mm)**2).mean()
    L=[]
    for d,p in zip(dirs,pick):
        im,A=render2(P,mid,u,[d],tau,gam,[p]);L.append((im[0]-T[d].reshape(-1,3)[p]).abs().mean()+((A[0]-m[d].reshape(-1)[p])**2).mean())
    return torch.stack(L).mean()
def staff_line(i,n=6000,seeds=()):
    """The staff's middle and direction: a stick that lies on wood coloured pixels from every side."""
    from scipy.ndimage import distance_transform_edt as edt
    T,m=load2(i);c=T.numpy();v=c.max(-1);R_,G_,B_=c[...,0],c[...,1],c[...,2];on=m.numpy()>0
    wood=on&(v>.25)&(R_>G_*1.13)&(R_<G_*1.75)&(G_>B_*1.12)&(R_<B_*2.9)
    dist=np.stack([np.minimum(edt(~w),4)/4 for w in wood]);bod=np.stack([np.minimum(edt(~w)/3,1) for w in on])
    Q=torch.tensor(np.maximum(np.minimum(dist,.45),bod)*.999+0*dist).float();Q=torch.where(torch.tensor(dist)<Q,torch.tensor(dist).float(),Q)
    t=torch.linspace(-.49,.49,48)[:,None]*STAFF
    def score(M,U):
        C=M[:,None]+t[None]*(U/U.norm(dim=1,keepdim=True))[:,None];s=0
        for d in range(16):
            X,Y,_=proj(C,d);ix=(X+65).floor().long().clamp(0,GW-1);iy=(Y+90).floor().long().clamp(0,GW-1);s=s+Q[d][iy,ix].mean(1)
        return s/16
    M=torch.randn(n,3)*torch.tensor([10.,12.,8.])+torch.tensor([0.,0.,34.]);U=torch.randn(n,3)
    for x in seeds: M[0],U[0]=x
    s=score(M,U);k=s.argsort()[:40];M,U=M[k],U[k]/U[k].norm(dim=1,keepdim=True);s=s[k];sg=1.
    for it in range(60):
        M2=M.repeat(12,1)+torch.randn(480,3)*3*sg;U2=U.repeat(12,1)+torch.randn(480,3)*.2*sg;s2=torch.cat([s,score(M2,U2)]);M2=torch.cat([M,M2]);U2=torch.cat([U,U2])
        S_=s2.reshape(13,-1);b=S_.argmin(0);j_=b*40+torch.arange(40);M,U,s=M2[j_],U2[j_]/U2[j_].norm(dim=1,keepdim=True),s2[j_];sg*=.94
    b=s.argmin();u=U[b]*(1 if U[b][2]>0 else -1);return M[b],u,float(s[b])
SL=[I[a+'L'] for a in ('hi','sh')];SR=[I[a+'R'] for a in ('hi','sh')];MID_=[I['pelvis'],I['chest']];FEET=[I['toL'],I['toR'],I['anL'],I['anR']]
def fit2(P,mid,u,i,n,lr=.09,rigid=.03,hold=(),pull=.02,keep=None,kw=0.,lift=False,slr=1.):
    """hold: (hand, ) kept on the staff; keep, kw: joints drawn to a known pose."""
    T,m=load2(i);near=near_pixels(m);P=P.clone().requires_grad_();mid=mid.clone().requires_grad_();u=un(u).clone().requires_grad_()
    opt=torch.optim.Adam([{'params':[P],'b':lr},{'params':[mid],'b':lr*.6*slr},{'params':[u],'b':lr*.02*slr}],lr=lr)
    for k in range(n):
        t=k/n;dirs=list(range(k%2,16,2))
        for g in opt.param_groups: g['lr']=g['b']*(1-.75*t)
        L=loss2(P,mid,u,T,m,dirs,1.-.6*t,2.-1.2*t,near,330)
        l=(P[BA[:,0]]-P[BA[:,1]]).norm(dim=1);L=L+rigid*(1+2*t)*(use*(l-lens)**2/(lens+2)).mean()
        L=L+.002*((P[SL]+P[SR])/2-P[MID_]-torch.tensor([[0,0,-2.5],[0,0,2.5]])).pow(2).mean()*(0.3 if lift else 1)+.01*(P[FEET,2].clamp(max=0)**2).mean()
        for h in hold:
            v=P[I[h]]-mid;w=un(u);L=L+pull*(v-w*v.dot(w)).pow(2).sum()/3
        if keep is not None: L=L+kw*((P-keep)**2).mean()
        # Knees bend forward, elbows back
        for s in 'LR':
            a,b,c=P[I['hi'+s]],P[I['kn'+s]],P[I['an'+s]];fw=torch.linalg.cross(torch.tensor([0,0,1.]),un(P[I['hiR']]-P[I['hiL']]));L=L+.003*((b-(a+c)/2).dot(fw)).clamp(max=.3).sub(.3).pow(2)
        L.backward();opt.step();opt.zero_grad()
    P,mid,u=P.detach(),mid.detach(),un(u.detach())
    with torch.no_grad(): e=float(loss2(P,mid,u,T,m,range(0,16),.4,.8,near,0))
    return P,mid,u,e
def pack_(P,mid,u): 
    P=P.clone();s=1 if u[2]>0 else -1;P[I['bow0']]=mid-u*STAFF/2;P[I['bow2']]=mid+u*STAFF/2;P[I['bow1']]=mid;return P
def staff_of(P): return (P[I['bow0']]+P[I['bow2']])/2,un(P[I['bow2']]-P[I['bow0']])
def swap(P):
    """The legs changed over, keeping the hips."""
    P=P.clone();h=(P[I['hiL']]+P[I['hiR']])/2;ax=un((P[I['hiR']]-P[I['hiL']])*torch.tensor([1,1,0.]));f=lambda v:v-2*ax*(v-h).dot(ax)
    o=P.clone()
    for n in ('hi','kn','an','to'): P[I[n+'L']]=f(o[I[n+'R']]);P[I[n+'R']]=f(o[I[n+'L']])
    return P
def save(part,res): torch.save(dict(res=res,rad=rad,col=col,cam=cam,lens=lens,names=N),D/f'poses_more_{part}.pt')
def full_loss(P,i):
    T,m=load2(i);near=near_pixels(m)
    with torch.no_grad(): return float(loss2(P,*staff_of(P),T,m,range(0,16,2),.6,1.,near,0))
if __name__=='__main__':
    part=sys.argv[1];t0=time.time();lf=D/'staff_more.pt';LINE=torch.load(lf) if lf.exists() else {}
    if part=='lines':
        print('staff',STAFF)
        for i in [286746,286753]+IDLE+SWING+RUN+TOWALK+STOP+[292976,287295]:
            m_,u,s=staff_line(i);LINE[i]=(m_,u,s);print(i,ID[i],'low',(m_-u*STAFF/2).numpy().round(1),'high',(m_+u*STAFF/2).numpy().round(1),round(s,3),round(time.time()-t0),flush=True)
            if i in DONE: P=ZS['%d_%d'%ID[i]];print('   fitted before',P[I['bow0']].round(1),P[I['bow2']].round(1))
        torch.save(LINE,lf)
    if part=='idle':
        res={};P=T_(ZS['3_0']);mid,u,_=LINE[286737];h=mid+u*(.5-.31)*STAFF
        base=[]
        for back in (0.,3.):  # hand on the staff, the other on the hip
            p=P.clone();p[I['haL']]=h;p[I['wrL']]=h+torch.tensor([.8,-3.,-.3]);p[I['elL']]=(p[I['shL']]+p[I['wrL']])/2+torch.tensor([-3.,-1.,-4.])
            p[I['haR']]=torch.tensor([6.5,3.5-back,31.]);p[I['wrR']]=torch.tensor([9.,1.5-back,32.]);p[I['elR']]=torch.tensor([13.,-3.-back,38.])
            base.append(fit2(p,mid,u,286737,420,hold=['haL'],lr=.12));print('base',base[-1][3],round(time.time()-t0),flush=True)
        b=min(base,key=lambda v:v[3]);b=fit2(*b[:3],286737,260,hold=['haL'],lr=.06);print('base',b[3],flush=True);res[286737]=pack_(*b[:3])
        for i in IDLE[1:]:
            p=res[{286735:286736,286740:286737,286741:286740,286742:286741}.get(i,286737)];f=fit2(p,*staff_of(p),i,170,hold=['haL'],lr=.05,keep=res[286737],kw=.002);res[i]=pack_(*f[:3]);print(i,round(f[3],4),round(time.time()-t0),flush=True)
        save('idle',res)
    def start(cands,i):
        """The best starting poses of many, by a quick look."""
        T,m=load2(i);near=near_pixels(m);near=[v[torch.randperm(len(v))[:350]] for v in near];o=[]
        with torch.no_grad():
            for n_,(p,md,u_) in cands: o.append((float(loss2(p,md,u_,T,m,range(0,16,2),1.,1.5,near,0)),n_,(p,md,u_)))
        return sorted(o,key=lambda v:v[0])
    def lean(P,a):
        """The body above the hips bent forward by a radians."""
        P=P.clone();c,s=np.cos(a),np.sin(a);h=(P[I['hiL']]+P[I['hiR']])/2;up=[k for k,n in enumerate(N) if n[:2] not in('hi','kn','an','to') and n!='pelvis'];v=P[up]-h
        P[up]=h+torch.stack([v[:,0],v[:,1]*c+v[:,2]*s,v[:,2]*c-v[:,1]*s],1);return P
    if part=='run':
        res={};md,u,_=LINE[287300]
        walk=[(f'{k}{"s" if sw else ""} lean{a}',(lean(swap(T_(ZS[f'6_{k}'])) if sw else T_(ZS[f'6_{k}']),a)+torch.tensor([0,0,dz]),md,u)) for k in range(0,22,1) for sw in (0,1) for a in (.15,.35) for dz in (0.,-2.)]
        for i in (287300,287308):
            md,u,_=LINE[i];c=start([(n_,(p,md,u)) for n_,(p,_,_) in walk],i);print(i,[(n_,round(e,4)) for e,n_,_ in c[:6]],flush=True);o=[]
            for e,n_,p in [c[0]]+[(0,'swapped',(swap(c[0][2][0]),md,u))]:
                f=fit2(*p,i,330,lr=.14,lift=True,rigid=.02);print('  from',n_,round(f[3],4),round(time.time()-t0),flush=True);o.append(f)
            b=min(o,key=lambda v:v[3]);b=fit2(*b[:3],i,160,lr=.07,lift=True);res[i]=pack_(*b[:3]);print(i,round(b[3],4),flush=True);save('run',res)
    if part=='run2':
        # From the two long strides forward and back in time; each frame keeps the better.
        res=torch.load(D/'poses_more_run.pt')['res'];err={}
        for a in (287300,287308):
            for st in (1,-1):
                prev=res[a];pp=None
                for n_ in range(1,5):
                    i=287296+(a-287296+st*n_)%16;g=prev+(.7*(prev-pp) if pp is not None else 0);md,u,_=LINE[i];f=fit2(g,md,u,i,170,lr=.11,lift=True);p=pack_(*f[:3])
                    if i not in err or f[3]<err[i]: 
                        if i in err: print('   meets',i,round(err[i],4),'->',round(f[3],4),'apart',round(float((p-res[i])[[I[n] for n in ('knL','anL','knR','anR','elL','elR')]].norm(dim=1).max()),1))
                        res[i]=p;err[i]=f[3]
                    else: print('   meets',i,'kept',round(err[i],4),'other',round(f[3],4),'apart',round(float((p-res[i])[[I[n] for n in ('knL','anL','knR','anR','elL','elR')]].norm(dim=1).max()),1))
                    pp,prev=prev,p;print(i,round(f[3],4),round(time.time()-t0),flush=True)
                save('run',res)
    if part=='ends':
        run=torch.load(D/'poses_more_run.pt')['res'];res={}
        allc=[(f'run{k}',v) for k,v in run.items()]+[(f'walk{k}',T_(ZS[f'6_{k}'])) for k in range(22)]+[('stand',T_(ZS['3_0'])),('5_0',T_(ZS['5_0']))]
        for i in TOWALK+STOP+[287295,292976]:
            md,u,_=LINE[i];cc=allc+[(f'fit{k}',v) for k,v in res.items()];c=start([(n_+s_,(p,md,u)) for n0,p0 in cc for n_,s_,p in ((n0,'',p0),(n0,'swap',swap(p0)))],i)
            f=fit2(*c[0][2],i,300,lr=.12,lift=True);w=fit2(swap(f[0]),*f[1:3],i,200,lr=.1,lift=True);res[i]=pack_(*min(f,w,key=lambda v:v[3])[:3]);print(i,ID[i],[(n_,round(e,3)) for e,n_,_ in c[:3]],round(f[3],4),'swapped legs',round(w[3],4),round(time.time()-t0),flush=True);save('ends',res)
    if part=='swing':
        idle=torch.load(D/'poses_more_idle.pt')['res'];res={}
        A_,Z_=T_(ZS['3_0']),idle[286735]
        for n_,i in enumerate([286773,286774,286775,286776,286777]):
            md,u,_=LINE[i];c=start([(f'mix{t:.1f}',(A_*(1-t)+Z_*t,md,u)) for t in (0,.2,.4,.6,.8,1.)]+[(k,(p,md,u)) for k,p in res.items()],i)
            o=[]
            for h in ((),('haR',),('haL',),('haL','haR')):
                f=fit2(*c[0][2],i,240,lr=.11,hold=h,pull=.004,slr=.5);o.append((f[3],h,f));P=f[0]
                dist=[round(float(torch.linalg.cross(P[I[x]]-f[1],f[2]).norm()),1) for x in ('haL','haR')];print(i,ID[i],c[0][1],'held by',h,round(f[3],4),'hands from staff L,R',dist,round(time.time()-t0),flush=True);torch.save((f,),D/f'staff_more_{i}_{"".join(h)}.pt')
            b=min(o,key=lambda v:v[0]);res[i]=pack_(*b[2][:3]);save('swing',res)
    if part=='arms':
        # Arms that settled folded the wrong way: try many other arms on each frame and fit again from the best.
        fixed={}
        F_={**torch.load(D/'poses_more_run.pt')['res'],**torch.load(D/'poses_more_ends.pt')['res']}
        dirs3=[un(torch.tensor(v)) for v in ((0,0,-1.),(.6,0,-.8),(0,.7,-.7),(0,-.7,-.7),(.5,-.7,-.5),(.8,-.5,0.),(0,-1.,-.1),(.5,.5,-.6))]
        fore=[un(torch.tensor(v)) for v in ((0,1.,0),(-.5,.8,0),(-.7,.6,.4),(0,.8,.6),(0,.7,-.7),(0,0,-1.),(-.8,.2,-.5),(-.9,.3,.2),(.4,.8,-.3),(0,-.6,-.8))]
        for i in [int(x) for x in sys.argv[2:]] or STOP+TOWALK+[287295,292976]+RUN:
            P=F_[i];md,u=staff_of(P);T,m=load2(i);near=[v[torch.randperm(len(v))[:220]] for v in near_pixels(m)];qk=lambda p:float(loss2(p,md,u,T,m,range(0,16,2),.6,1.,near,0))
            with torch.no_grad():
                for s,sg in (('L',-1),('R',1)):
                    now=qk(P);sh=P[I['sh'+s]];o=[]
                    for a in dirs3:
                        for b in fore:
                            a_,b_=a*torch.tensor([sg,1,1.]),b*torch.tensor([sg,1,1.]);p=P.clone();p[I['el'+s]]=sh+a_*7.7;p[I['wr'+s]]=p[I['el'+s]]+b_*7.8;p[I['ha'+s]]=p[I['wr'+s]]+b_*3.8;o.append((qk(p),p))
                    e,p=min(o,key=lambda v:v[0]);far=float((p-P).norm(dim=1).max());print(i,ID[i],s,'now',round(now,4),'other arm',round(e,4),'apart',round(far,1),flush=True)
                    if e<now+.004 and far>4: fixed.setdefault(i,[]).append(p)
            if i in fixed:
                near=near_pixels(m);e0=float(loss2(P,md,u,T,m,range(16),.4,.8,near,0).detach());best=(P,md,u,e0)
                for p in fixed[i]:
                    f=fit2(p,md,u,i,220,lr=.1,lift=True)
                    if f[3]<best[3]: best=f
                print('   refit',round(e0,4),'->',round(best[3],4),round(time.time()-t0),flush=True);fixed[i]=pack_(*best[:3]);
            save('arms',{k:v for k,v in fixed.items() if not isinstance(v,list)})
    if part=='run3':
        # Arms handed on from the neighbours in time, where that fits better.
        res={**torch.load(D/'poses_more_run.pt')['res'],**{i:p for i,p in torch.load(D/'poses_more_arms.pt')['res'].items() if i in RUN}};arms=torch.load(D/'poses_more_arms.pt')['res']
        for i in [287296+k for k in (9,8,7,6,15,0,1,9,8,10)]:
            T,m=load2(i);near=near_pixels(m)
            with torch.no_grad(): best=(res[i],*staff_of(res[i]),float(loss2(res[i],*staff_of(res[i]),T,m,range(16),.4,.8,near,0)))
            e0=best[3];w=''
            for o in (-1,1):
                q_=res[287296+(i-287296+o)%16];p=res[i].clone()
                for s in 'LR':
                    for n_ in ('el','wr','ha'): p[I[n_+s]]=p[I['sh'+s]]+q_[I[n_+s]]-q_[I['sh'+s]]
                f=fit2(p,*staff_of(p),i,200,lr=.09,lift=True)
                if f[3]<best[3]: best=f;w=o
            new=pack_(*best[:3]);print(i-287296,round(e0,4),'->',round(best[3],4),'from',w,'hands moved',(new-res[i])[[I['haL'],I['haR']]].norm(dim=1).numpy().round(1),round(time.time()-t0),flush=True);res[i]=new;arms[i]=new;save('arms',arms)
