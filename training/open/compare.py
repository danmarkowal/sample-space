"""A line for each network, on every test set. compare.py <network>..."""
import os,sys; from score import *; import glob
def named(d):
    rows=[json.loads(l) for l in open(d+'/rows.jsonl')]; f=np.fromfile(d+'/features.f32','<f4').reshape(len(rows),-1); k=json.load(open(d+'/kinds.json')); s=np.fromfile(d+'/support.f32','<f4').reshape(len(rows),-1); return rows,f,k,s
own=named('sets/own-b'); outs={}
for s in ('fsdeval','hiphop','swaphits','nsynth','vocalset','speech','fstest'):
    if os.path.exists(f'data/{s}/rows.jsonl'): outs[s]=load(s)
print(f"{'network':22}{'own packs':>14}"+''.join(f'{s:>14}' for s in outs)+f"{'outside mean':>15}")
for n in sys.argv[1:]:
    net=Net(n if '/' in n else f'nets/{n}.json'); rows,f,k,s=own; s=s[:,[k.index(c) for c in net.c]]; g=net(f)[0].argmax(1); i=s.max(1)>0; a=s>=s.max(1,keepdims=True)-1e-3; G=np.array([top(c) for c in net.c])
    line=[(a[i][np.arange(i.sum()),g[i]].mean(),(a[i]&(G[None]==G[g[i]][:,None])).any(1).mean())]
    for r,f in outs.values():
        by=collections.defaultdict(list)
        for x,q in zip(r,net(f)[0].argmax(1)): c=net.c[q]; b=x['t']['accept']; by[x['t'].get('label') or b[0]].append((c in b,top(c) in {top(z) for z in b}))
        v=np.array([z for l in by.values() for z in l]); line.append(tuple(v.mean(0)))
    print(f'{n.split("/")[-1][:21]:22}'+''.join(f'{a:>8.1%}{b:>6.0%}' for a,b in line)+f'{np.mean([x[0] for x in line[1:]]):>9.1%}{np.mean([x[1] for x in line[1:]]):>6.0%}')
