"""run.py PART ANIM:FRAME,.. : solves frames one after another; each may start from the solved bank, the frames done so far, tipped copies."""
from fk import *
part=sys.argv[1];F=W_/f'res_{part}.pt';res=torch.load(F) if F.exists() else {}
opt=dict(s.split('=') for s in sys.argv[3:]);tips=[float(v) for v in opt.get('tips','0').split(',')]
allr={}
for f in W_.glob('res_*.pt'):
    for i,(p,e) in torch.load(f).items():
        if i not in allr or e<allr[i][1]: allr[i]=(p,e)
for s in sys.argv[2].split(','):
    fr=tuple(map(int,s.split(':')));i=bank(*fr);d=list(range(16)) if fr[0] not in(128,129) or fr[1]>4 else [0,1,2,3,4,12,13,14,15]
    if 'dirs' in opt: d=list(map(int,opt['dirs'].split(',')))
    base=torch.cat([OK,torch.stack([v[0] for v in allr.values()])]) if allr else OK
    base=torch.cat([base,mirror_legs(base)]);c=centre(fr,d);P=[]
    for a,w in [(a,w) for a in tips for w in map(float,opt.get('yaw','0').split(','))]:
        q_=turn(turn(base,a),w,2);J=joints(q_)[0];bc=J[:,[I[n] for n in ('pelvis','chest','hiL','hiR','knL','knR','elL','elR','shL','shR')]].mean(1);q_[:,:3]+=c-bc;P.append(q_)
        z=q_.clone();z[:,2]+=3;P.append(z)
    P=torch.cat(P);kw={}
    if 'stick' in opt:
        M,U,q_=stick(fr);print('stick',(M-U*32.6).numpy().round(1),(M+U*32.6).numpy().round(1),round(q_,3));P=put_stick(P,M,U);kw=dict(staff=(M,U),ks=.1)
    p,e=solve(fr,P,dirs=d,hold=opt.get('hold',''),limb=int(opt.get('limb',2)),**kw)
    if i not in res or e<res[i][1]: res[i]=(p,e);torch.save(res,F)
    if i not in allr or e<allr[i][1]: allr[i]=(p,e)
