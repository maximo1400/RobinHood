import sys,os,re,glob,collections
sys.path.insert(0,os.path.dirname(__file__))
from table import run
S=os.path.dirname(__file__)+'/..'
NAMES={'EmbTut_FoC_EC':'Debut (tutorial ambush)','H01_Lin_VL':'H01 Lincoln','H02_Not_EC':'H02 Nottingham','H03_Der_MK':'H03 Derby','H04_Lei_VL':'H04 Leicester','H05_Lin_EC':'H05 Lincoln','H07_Not_MK':'H07 Nottingham (Silver Arrow)','H09_Not_VL':'H09 Nottingham','H10_Yor_VL':'H10 York','H12_Not_MP':'H12 Nottingham','S01_Not_VL':'S01 Nottingham (free Stuteley)','S02_Lei_MP':'S02 Leicester (Will)','S03_FoB_MP':'S03 Forest (Little John)','S04_Der_EC':'S04 Derby (Tuck)','S05_Yrk_EC':'S05 York (Marian)','Str01_Lin_EC':'Str01 Lincoln (strategic)','Str02_Der_MP':'Str02 Derby (strategic)','Str03_Yor_MK':'Str03 York (strategic)','sherwood':'Sherwood HQ','SherwoodOutro':'Epilogue'}
OVR={  # (mission, row-prefix) -> (status, note)
 ('H10_Yor_VL','StartUp.CheckVictoryCondition'):('**broken**','B2: entering DuelZone makes the other PCs unavailable (#38); engine #253 skips unavailable PCs, so the 25/26 check fails → defeat at the duel start'),
 ('H10_Yor_VL','DuelZone.EnterZone'):('works → triggers B2','RecordCharacterAvailable(0) on every other PC, then defeat 1 s later'),
 ('Tac03_FoC_MP','Officier.FilterAIEvent'):('**broken**','B3: officer sighting call (msg 1002 to 7 knights/swordsmen) never sent'),
}
def status(m,row):
    trig,summ,st,n=row
    for (mm,p),(s,note) in OVR.items():
        if mm==m and trig.startswith(p): return s,note
    if trig.endswith('.FilterAIEvent'): return '**broken**','B3: FilterAIEvent never dispatched'
    if 'SetAIState' in summ: return (st if st!='works' else 'runs')+', **SetAIState ignored**','B4: AI state write discarded'
    if m=='Tac03_FoC_MP' and trig.endswith('.ProcessMessage') and n==0 and re.match(r'(Chevalier|Epee)\d',trig): return '**broken**','B3: only reached from Officier.FilterAIEvent'
    H={'Initialize','PostInitialize','Hourglass','CheckVictoryCondition','ProcessMessage','EnterZone','ExitZone','ReachPoint','IsTaken','ActionChange','FilterAIEvent','Finalize','HandleEvent'} | {x for x in ['ActivatedByArrow','ActivatedBySword','ActivatedByLever','ActivatedByHand','ActivatedByStone','ActivatedByApple','ActivatedByHeal','ActivatedByListenable']}
    fn=trig.rsplit('.',1)[1]
    if fn=='Finalize': return 'not reached','B7: Finalize only runs on Game.exe end/abort paths; engine never calls it'
    if fn=='ActionChange' and trig.startswith('hidden_pc') and n==0: return 'n/a (harness)','SCOT bush slot empty with the harness team'
    if fn not in H:
        return ('works' if st=='works' else ('partial' if st.startswith('partial') else 'not reached')), 'script-internal function (CALL)'
    note={'works':'covered','not reached':'handler never ran','unverified':'handler ran, branch not taken'}.get(st, 'some branches not taken' if st.startswith('partial') else '')
    return st,note
def section(m):
    rows,pop=run(m)
    log=open(f'{S}/out2/{m}.log').read()
    oc=re.search(r'^t(\d+) OUTCOME (\w+)',log,re.M)
    ex=re.search(r'^EXIT via location (\d+) (.*)$',log,re.M)
    adds=len(re.findall('ObjectiveAdded',log)); dones=len(set(re.findall(r'ObjectiveDone \{ text: (\d+)',log)))
    dl=sorted(set(re.findall(r'DIALOG (\d+)',log)))
    pp=len(set(re.findall(r'Popup \{ text: (\d+)',log)))
    out=[f"### {NAMES.get(m,m)} — `{m}`\n"]
    res = f"{oc.group(2)} at {int(oc.group(1))/25:.0f} s" if oc else "no outcome"
    if ex: res+=f" (after all PCs were placed in sector {ex.group(1)} {ex.group(2) if ex.group(2)!='None' else ''})"
    out.append(f"Explorer: **{res}**; objectives added {adds}, distinct completed {dones}; popups {pp}; dialogues {', '.join(dl) or '—'}; script scroll hint popups {pop.get('scroll popups ok',0)}/{pop.get('scroll popups',0)} shown.\n")
    out.append("| Step (class.handler) | Script effects | Status | Evidence |\n|---|---|---|---|")
    grp=collections.OrderedDict()
    for r in rows:
        trig,summ,st,n=r
        s,note=status(m,r)
        cls,fn=trig.rsplit('.',1)
        base=re.sub(r'\d+[a-z]?$','',cls) if cls!='StartUp' else cls
        key=(base,fn,summ,s,note)
        grp.setdefault(key,[]).append((cls,n))
    for (base,fn,summ,s,note),lst in grp.items():
        name=f"{lst[0][0]}.{fn}" if len(lst)==1 else f"{base}* ×{len(lst)}.{fn}"
        calls=sum(n for _,n in lst)
        out.append(f"| `{name}` | {summ.replace('|','/')} | {s} | {note}; calls {calls} |")
    return '\n'.join(out)+'\n'
if __name__=='__main__':
    ms=sorted(os.path.basename(p)[:-4] for p in glob.glob(f'{S}/dis/*.txt'))
    for m in ms: print(section(m))
