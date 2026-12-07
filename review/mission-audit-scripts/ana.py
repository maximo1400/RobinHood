import re,sys,glob,os
D=os.path.dirname(__file__)+'/../dis'
def parse(path):
    classes=[];cur=None;fn=None
    for line in open(path):
        m=re.match(r'^class (\S+)',line)
        if m: cur={'name':m.group(1),'funcs':[]};classes.append(cur);fn=None;continue
        m=re.match(r'^  func (\S+)\s+; quads (\d+)\.\.(\d+)',line)
        if m and cur is not None:
            fn={'name':m.group(1),'n':int(m.group(3))-int(m.group(2)),'lines':[]};cur['funcs'].append(fn);continue
        if fn is not None and re.match(r'^\s+\d+\s',line) or (fn is not None and re.match(r'^   L\d+',line)):
            fn['lines'].append(line.rstrip())
    return classes
def natives(fn):
    out=[]
    for l in fn['lines']:
        m=re.search(r'NATIVECALL (\w+)\(([^)]*)\)',l)
        if m: out.append(m.group(1)+'('+re.sub(r'\w+:','',m.group(2))+')')
    return out
if __name__=='__main__':
    mode=sys.argv[1]; f=sys.argv[2]
    cl=parse(f if os.path.exists(f) else glob.glob(D+'/'+f+'*.txt')[0])
    funcs=sys.argv[3].split(',') if len(sys.argv)>3 else None
    for c in cl:
        for fn in c['funcs']:
            if fn['n']<=6: continue
            if funcs and fn['name'] not in funcs: continue
            if mode=='sum':
                print(f"{c['name']}.{fn['name']} [{fn['n']}]: "+' '.join(natives(fn))[:1500])
            elif mode=='full':
                print(f"### {c['name']}.{fn['name']}"); print('\n'.join(fn['lines']))
