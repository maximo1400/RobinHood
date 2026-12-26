"""Which poses still need rendering; equal ones are linked. Prints N lists."""
import sys,numpy as np;from pathlib import Path
D=Path(__file__).parent;z=np.load(D/'poses.npz');O=D/'out2';seen={};todo=[]
keys=[k for k in z.files if k not in('names','cam')]
have={k for k in keys if (O/f'{k}.png').exists()}
for k in sorted(keys,key=lambda k:(k not in have,)): 
    b=z[k].tobytes()
    if b in seen:
        if k not in have: (O/f'{k}.png').unlink(missing_ok=True);(O/f'{k}.png').symlink_to(f'{seen[b]}.png')
    else:
        seen[b]=k
        if k not in have: todo.append(k.replace('_',':'))
n=int(sys.argv[1]);[Path(D/f'todo{i}').write_text(' '.join(todo[i::n])) for i in range(n)];print(len(have),len(todo))
