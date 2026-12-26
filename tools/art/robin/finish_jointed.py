"""finish.py : res_*.pt -> poses_climb.npz. Cycles smoothed, breathing smoothed, standing feet held still, all in bone directions so lengths never change."""
from fk import *
np.set_printoptions(linewidth=200,suppress=True)
res={};fix_={}
for f in sorted(W_.glob('res_*.pt')):
    for i,(p,e) in torch.load(f).items():
        o=f.stem.startswith('res_fix')   # a refit replaces, whatever its loss (it may see fewer sides)
        if o: fix_[i]=(p,e)
        elif i not in res or e<res[i][1]: res[i]=(p,e)
res.update(fix_);P={i:v[0].clone() for i,v in res.items()}
def norm(p):
    p=p.clone();R=frame6(p[None,3:9])[0];p[3:6],p[6:9]=R[:,0],R[:,2]
    for a in (9,15): R=frame6(p[None,a:a+6])[0];p[a:a+3],p[a+3:a+6]=R[:,0],R[:,2]
    for a in list(range(21,57,3))+[64]: p[a:a+3]=un(p[a:a+3])
    return p
P={i:norm(p) for i,p in P.items()}
for i,p in P.items():   # the staff has no visible top: bow2 is the end by his left shoulder, or the one before him when it is in his hand
    a=ID[i][0];v=p[64:67]
    if (v[1]<0) if a in (97,98,99,127) else (v@frame6(p[None,9:15])[0]@T_([-.4,0,.9])<0): p[64:67]=-v
def cyc(ids,keep):
    v=np.array([P[i].numpy() for i in ids],float);F=np.fft.rfft(v,axis=0);F[keep:]=0;w=np.fft.irfft(F,len(v),axis=0);print('cycle moved mean/max',np.abs(v-w)[:,:3].max().round(2),np.abs(joints(T_(w))[0]-joints(T_(v))[0]).max().round(decimals=2).item());[P.__setitem__(i,norm(T_(x))) for i,x in zip(ids,w)]
MX=torch.tensor([-1.,1,1])
def halves(ids):
    """Left half a cycle on does what right does now: the mean of the two (limbs only)."""
    n=len(ids);o=[P[i].clone() for i in ids]
    for k in range(n):
        for a,b in ((21,30),(39,48)):
            for x,y in ((a,b),(b,a)):
                P[ids[k]][x:x+9]=((o[k][x:x+9].view(3,3)+o[(k+n//2)%n][y:y+9].view(3,3)*MX)/2).reshape(-1)
ids=lambda a:[bank(a,k) for k in range(len(look.byid[a][8]['frames']))]
have=lambda a:all(i in P or i in SOLVED for i in ids(a))
if have(35): halves(ids(35));cyc(ids(35),6)
if have(20): halves(ids(20));cyc(ids(20),6)
if have(130): cyc(ids(130),3)
if have(133):
    a,b,c=ids(133)[:3];m=(P[a]+2*P[b]+P[c])/4
    for i in (a,b,c): P[i]=norm(.5*P[i]+.5*m)
FEET=json.loads((W_/'feet.json').read_text()) if (W_/'feet.json').exists() else []
def pin(p,feet):
    """The root moved and the legs bent a little so that the ankles and toes stand at feet {side: (ankle, toe)}."""
    q0=norm(p);d=torch.zeros(NP,requires_grad=True);idx=[0,1,2]+[21+3*k+j for s in feet for k in ((0,1,2) if s=='L' else (3,4,5)) for j in range(3)];M=torch.zeros(NP);M[idx]=1;opt=torch.optim.Adam([d],lr=.02);J0=joints(q0[None])[0][0]
    for _ in range(400):
        J=joints((q0+d*M*torch.cat([torch.ones(3)*5,torch.ones(NP-3)]))[None])[0][0];e=sum(((J[I['an'+s]]-T_(v[0]))**2).sum()+((J[I['to'+s]]-T_(v[1]))**2).sum() for s,v in feet.items())+.08*((J-J0)**2).sum(1).mean();e.backward();opt.step();opt.zero_grad()
    return norm((q0+d*M*torch.cat([torch.ones(3)*5,torch.ones(NP-3)])).detach())
goal={}
for side,group in FEET:   # the same foot stands in these frames; a frame solved before says where
    J={bank(*g):(T_(Z[SOLVED[bank(*g)]]) if bank(*g) in SOLVED else joints(P[bank(*g)][None])[0][0]) for g in group};an=torch.stack([j[I['an'+side]] for j in J.values()]);to=torch.stack([j[I['to'+side]] for j in J.values()]);print('foot',side,group,'slid',np.ptp(an.numpy(),0).round(1),np.ptp(to.numpy(),0).round(1))
    old_=[k for k,i in enumerate(J) if i in SOLVED] or range(len(J))
    for i in J: goal.setdefault(i,{})[side]=(an[list(old_)].mean(0),to[list(old_)].mean(0))
for i,g in goal.items():
    if i in P: P[i]=pin(P[i],g)
out={};mis=[]
def full(i):
    J,F=joints(P[i][None]);h=J[0,I['head']];R=F[2][0];return np.concatenate([J[0].numpy(),(h+10*R[:,1]).numpy()[None],(h+10*R[:,2]).numpy()[None]]).astype(float)
def old(k):
    p=params(Z[k]);J=Z[k].astype(float);h=J[I['head']];f=J[I['hatf']]-h;f[2]=0;f/=np.linalg.norm(f);cx=J[I['shR']]-J[I['shL']];c=np.cross([0,0,1.],cx);c/=np.linalg.norm(c);f=.75*f+.25*c+[0,0,.02];f/=np.linalg.norm(f);x=np.cross(f,[0,0,1]);x/=np.linalg.norm(x);u=np.cross(x,f);return np.concatenate([J,(h+10*f)[None],(h+10*u)[None]])   # as model.py turns the head there
for a in [35,34,36,37,38,39,19,20,21,22,23,24,31,32,33,25,26,27,28,29,30,97,98,99,127,128,129,130,131,132,133,49,44,45]:
    for k,f in enumerate(look.byid[a][8]['frames']):
        if f[0] in SOLVED: out[f'{a}_{k}']=old(SOLVED[f[0]])
        elif f[0] in P: out[f'{a}_{k}']=full(f[0])
        else: mis.append((a,k))
np.savez(W_/'poses_climb.npz',names=np.array(N+['hdf','hdu']),cam=np.array(cam),**out);print(len(out),'missing',mis)
