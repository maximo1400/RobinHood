import re,sys,os,collections
S=os.path.dirname(__file__)+'/..'
KEY={'ShowDialogBox':'dialog','RecordPlayDialog':'dialog','AddObjective':'obj+','CompleteObjective':'obj✓','SetMissionEndState':'endstate','SetMissionEndFlag':'endcheck',
 'RecordCharacterAvailable':'avail','SetCharacterAvailable':'avail','Activate':'activate','Deactivate':'deactivate','AddPCToGang':'joins gang','DisplayPopupText':'popup','RecordDisplayPopupText':'popup',
 'WinBlazon':'blazon+','LoseBlazon':'blazon-','Debrief':'debrief','SetAIState':'SetAIState','UnlockAI':'unlockAI','RecordUnlockAI':'unlockAI','SetDoorActivation':'door','ActivatePatch':'patch','DeactivatePatch':'patch-',
 'SendMessage':'msg','SendMessageWithArguments':'msg','RecordSendMessage':'msg','RecordSendMessageWithArguments':'msg','RecordEnterGame':'enter','SetPatrolPath':'path','ConfiscateMoney':'confiscate','RecordSpeak':'speak','RecordSpeakPC':'speak','SetScriptGlobal':'global','TestPCActionTable253':'#253','TestPCActionTable255':'#255','HasAnyPCAction':'#210'}
def run(m, od='out2'):
    cov=collections.defaultdict(set); calls={}
    if os.path.exists(f'{S}/{od}/{m}.cov'):
        for l in open(f'{S}/{od}/{m}.cov'):
            c,pc=l.rsplit(' ',1); cov[c].add(int(pc))
        for l in open(f'{S}/{od}/{m}.calls'):
            c,f,n=l.split(); calls[(c,f)]=int(n)
    funcs=[];cls=None;fn=None
    for line in open(f'{S}/dis/{m}.txt'):
        mm=re.match(r'^class (\S+)',line)
        if mm: cls=mm.group(1); continue
        mm=re.match(r'^  func (\S+)\s+; quads (\d+)\.\.(\d+)',line)
        if mm: fn=[cls,mm.group(1),[]]; funcs.append(fn); continue
        mm=re.match(r'^\s+(\d+)  [0-9a-f]{2} [0-9a-f]{16}  (.*)',line)
        if mm and fn:
            pc=int(mm.group(1)); t=mm.group(2)
            x=re.search(r'NATIVECALL (\w+)\(([^)]*)\)',t)
            if x and x.group(1) in KEY:
                a=re.findall(r'=(-?\d+)',x.group(2))
                lab=KEY[x.group(1)]
                if lab in('obj+','obj✓','popup','dialog','msg','endstate','#253','#255','#210','SetAIState','global') and a: lab+=' '+a[-1] if lab not in('obj+',) else ' '+a[0]
                fn[2].append((pc,lab, pc in cov.get(fn[0],())))
    rows=[]; popups=collections.Counter()
    for c,f,ev in funcs:
        if not ev: continue
        n=calls.get((c,f),0)
        labs=[l for _,l,_ in ev]
        cnt=collections.Counter(labs)
        summ=', '.join(f"{k}×{v}" if v>1 else k for k,v in cnt.items())
        covd=sum(1 for *_,x in ev if x)
        if f=='IsTaken' and set(l.split()[0] for l in labs)<= {'popup'}:
            popups['scroll popups']+=1; 
            if covd: popups['scroll popups ok']+=1
            continue
        if covd==len(ev): st='works'
        elif covd: st=f'partial ({covd}/{len(ev)})'
        else: st='unverified' if n else 'not reached'
        trig={'StartUp':'StartUp'}.get(c, re.sub(r'_[0-9a-f]{8}$','',c))
        rows.append((f"{trig}.{f}", summ, st, n))
    return rows, popups
if __name__=='__main__':
    rows,p=run(sys.argv[1])
    for r in rows: print(r)
    print(p)
