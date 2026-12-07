import re,sys,os,collections
S=os.path.dirname(__file__)+'/..'
SKIP={'GetActor','GetLocation','GetPath','GetNullActor','GetContextActor','IncrementSequenceLevel','BeginSequence','EndSequence','GetScriptGlobal','GetMainPC','IsSame','GetPatch','GetGate','IsDead','GetSelfObject'}
def analyse(m, show_all=False):
    cov=collections.defaultdict(set)
    for l in open(f'{S}/out/{m}.cov'):
        c,pc=l.rsplit(' ',1); cov[c].add(int(pc))
    calls={}
    for l in open(f'{S}/out/{m}.calls'):
        c,f,n=l.split(); calls[(c,f)]=int(n)
    cls=None;fn=None;out=[]
    funcs=[]
    for line in open(f'{S}/dis/{m}.txt'):
        mm=re.match(r'^class (\S+)',line)
        if mm: cls=mm.group(1); fn=None; continue
        mm=re.match(r'^  func (\S+)\s+; quads (\d+)\.\.(\d+)',line)
        if mm:
            fn=[cls,mm.group(1),int(mm.group(2)),int(mm.group(3)),[]]; funcs.append(fn); continue
        mm=re.match(r'^\s+(\d+)  [0-9a-f]{2} [0-9a-f]{16}  (.*)',line)
        if mm and fn: fn[4].append((int(mm.group(1)),mm.group(2)))
    for cls,f,a,b,qs in funcs:
        if b-a<=6: continue
        c=cov.get(cls,set())
        un=[(pc,t) for pc,t in qs if pc not in c]
        nat=[]
        for pc,t in un:
            x=re.search(r'NATIVECALL (\w+)\(([^)]*)\)',t)
            if x and x.group(1) not in SKIP:
                args=re.sub(r'\w+:T\d+=','',x.group(2)); args=re.sub(r'\w+:[TSPHG]\d+','?',args)
                nat.append(f"{x.group(1)}({args})@{pc}")
            x=re.search(r'(\w+) := (\d+)$',t)
        called=calls.get((cls,f),0)
        if nat or show_all:
            tag='NEVER' if called==0 else f'called{called}'
            out.append(f"{cls}.{f} [{tag}, {len(un)}/{len(qs)} uncovered]: "+' '.join(nat)[:900])
    return out
if __name__=='__main__':
    for l in analyse(sys.argv[1]): print(l)
