"""Scores a network by sound alone against the truth tables. score.py <network.json> <set>..."""
import json,sys,numpy as np,collections
PAR={'closed-hat':'hat','open-hat':'hat','hat':'drums','crash':'cymbal','ride':'cymbal','cymbal':'drums','break':'drum-loop','top-loop':'drum-loop','fill':'drum-loop','drum-loop':'drums','kick':'drums','snare':'drums','clap':'drums','percussion':'drums','sub':'bass','synth':'melodic','keys':'melodic','guitar':'melodic','orchestral':'melodic','sung':'vocal','spoken':'vocal','chop':'vocal','vocoder':'vocal','riser':'effect','downlifter':'effect','impact':'effect','reverse':'effect','ambience':'effect'}
top=lambda k: top(PAR[k]) if k in PAR else k
class Net:
    def __init__(s,p):
        n=json.load(open(p)); s.c=n['classes']; s.n={k:s.l(v) if isinstance(v,dict) else [s.l(x) for x in v] for k,v in n.items() if k in('first','second','kinds','form','voices','embed')}; s.m=np.array(n['mean']); s.s=np.array(n['scale'])
    def l(s,v): return np.array(v['weights'],'float32').reshape(-1,v['inputs']),np.array(v['bias'],'float32')
    def __call__(s,f):
        a=lambda x: np.where(x>0,x,.05*x); r=lambda x,l: x@l[0].T+l[1]; sm=lambda x:(lambda e:e/e.sum(1,keepdims=True))(np.exp(x-x.max(1,keepdims=True)))
        x=np.clip((f-s.m)*s.s,-5,5).astype('float32'); h=a(r(a(r(x,s.n['first'])),s.n['second'])); k=sm(r(h,s.n['kinds'])); v=[s.c.index(c) for c in('vocal','sung','spoken')]
        k[:,v]=k[:,v].sum(1,keepdims=True)*sm(r(a(r(x,s.n['voices'][0])),s.n['voices'][1])); return k,sm(r(h,s.n['form']))[:,1]
def load(set_):
    import os; bad=json.load(open('bad.json')) if os.path.exists('bad.json') else {}
    truth={}
    import glob
    for t in glob.glob('truth/*.jsonl'):
        for l in open(t):
            r=json.loads(l)
            if r['set']==set_ and r['path'] not in bad: truth[r['path'].split('/',1)[1]]=r
    rows=[json.loads(l) for l in open(f'data/{set_}/rows.jsonl')]; f=np.fromfile(f'data/{set_}/features.f32','<f4').reshape(len(rows),-1)
    keep=[i for i,r in enumerate(rows) if r['path'] in truth and truth[r['path']].get('accept')]; return [rows[i]|{'t':truth[rows[i]['path']]} for i in keep],f[keep]
if __name__=='__main__':
    net=Net(sys.argv[1])
    for s in sys.argv[2:]:
        rows,f=load(s); k,form=net(f); g=[net.c[i] for i in k.argmax(1)]
        by=collections.defaultdict(list)
        for r,x in zip(rows,g): 
            a=r['t']['accept']; by[r['t'].get('label') or a[0]].append((x in a, top(x) in {top(b) for b in a}, x))
        e=np.array([v[:2] for l in by.values() for v in l]); m=np.array([[np.mean([v[0] for v in l]),np.mean([v[1] for v in l])] for l in by.values()])
        print(f'## {s}: {len(e)} files, type {e[:,0].mean():.1%}, group {e[:,1].mean():.1%} | average over labels: type {m[:,0].mean():.1%}, group {m[:,1].mean():.1%}')
        if '-v' in sys.argv[0:0] or len(sys.argv)<9:
            for l,v in sorted(by.items(),key=lambda x:-len(x[1])): print(f"   {l[:32]:33}{len(v):5} type {np.mean([x[0] for x in v]):4.0%} group {np.mean([x[1] for x in v]):4.0%}  {collections.Counter(x[2] for x in v).most_common(4)}")
