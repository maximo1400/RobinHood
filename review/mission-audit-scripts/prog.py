import re,sys,os,collections
S=os.path.dirname(__file__)+'/..'
KEY={'ShowDialogBox','AddObjective','CompleteObjective','SetMissionEndState','SetMissionEndFlag','RecordCharacterAvailable','RecordPlayDialog','RecordEnterGame','SetCharacterAvailable','Activate','SetAIAttitude','AddPCToGang','DisplayPopupText','RecordDisplayPopupText','WinBlazon','LoseBlazon','Debrief','SelectPC','SetRansomMoney','AddPCToNextMissionTeam','SetActionAvailable','RecordActionAvailable','ConfiscateMoney','SetBeamMeLocation','SetAIState','UnlockAI','RecordUnlockAI','SetDoorActivation','RecordLockUser','RecordUnLockUser','Freeze','RecordFreezeAll'}
def load(m, outdir='out'):
    cov=collections.defaultdict(set)
    p=f'{S}/{outdir}/{m}.cov'
    if os.path.exists(p):
        for l in open(p):
            c,pc=l.rsplit(' ',1); cov[c].add(int(pc))
    rows=[];cls=fn=None;lastint={}
    for line in open(f'{S}/dis/{m}.txt'):
        mm=re.match(r'^class (\S+)',line)
        if mm: cls=mm.group(1); continue
        mm=re.match(r'^  func (\S+)',line)
        if mm: fn=mm.group(1); continue
        mm=re.match(r'^\s+(\d+)  [0-9a-f]{2} [0-9a-f]{16}  (.*)',line)
        if not mm: continue
        pc=int(mm.group(1)); t=mm.group(2)
        x=re.search(r'NATIVECALL (\w+)\(([^)]*)\)',t)
        if x and x.group(1) in KEY:
            args=re.sub(r'\w+:T\d+=','',x.group(2)); args=re.sub(r'\w+:[TSPHG]\d+','?',args)
            rows.append((cls,fn,pc,f"{x.group(1)}({args})", pc in cov.get(cls,())))
    return rows
if __name__=='__main__':
    m=sys.argv[1]; od=sys.argv[2] if len(sys.argv)>2 else 'out'
    rows=load(m,od)
    for cls,fn,pc,call,c in rows:
        print(('  ok ' if c else 'MISS ')+f"{cls}.{fn}@{pc}: {call}")
