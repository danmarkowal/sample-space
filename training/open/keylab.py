"""What the key profiles say about sounds with a known key; the sets the key scripts learn and test on."""
import json,numpy as np,torch,re,sys,os
from keyscore import score
src=open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../src/analysis/key.rs')).read()
W=[np.array([float(x) for x in re.findall(r'-?\d+\.\d+',re.search(r'const %s: \[f32; 37\] = \[(.*?)\];'%n,src,re.S)[1])]) for n in('MAJOR','MINOR')]
def x24(ch):  # n,3,12 -> n,12,37
    ch=np.sqrt(np.asarray(ch,'float64')); r=[np.concatenate([np.roll(ch[:,p],-k,1) for p in range(3)]+[np.ones((len(ch),1))],1) for k in range(12)]; return np.stack(r,1)
def guess(w,ch): X=x24(ch); s=np.stack([X@w[0],X@w[1]],2).reshape(len(ch),24); p=np.exp(s-s.max(1,keepdims=True)); p/=p.sum(1,keepdims=True); return p
def sets():
    out={}
    r=[json.loads(l) for l in open('data/own/rows.jsonl')]; out['own']=[(x['chroma'],tuple(x['named_key']),x['pack'],x) for x in r if x['named_key'] and x['named_key'][1] is not None and x['tonality']>.2]
    t={json.loads(l)['path'].split('/',1)[1]:json.loads(l) for l in open('truth/musicbench.jsonl')}; r=[json.loads(l) for l in open('data/musicbench/rows.jsonl')]
    out['musicbench']=[(x['chroma'],tuple(t[x['path']]['key']),t[x['path']]['group'],x) for x in r if t[x['path']]['keyprob']>=.8]
    for s in('fstrain','fstest','gstrain','gstest'):
        if os.path.exists(f'data/{s}/rows.jsonl'):
            t={}
            f='truth/fs.jsonl' if s[0]=='f' else 'truth/gs.jsonl'
            for l in open(f): y=json.loads(l); t[y['path']]=y
            r=[json.loads(l) for l in open(f'data/{s}/rows.jsonl')]; v=[]
            for x in r:
                y=t.get(f"{s}/{x['path']}"); k=y and (y.get('expert_key') or y.get('key'))
                if k: v.append((x['chroma'],tuple(k),y['group'],x))
            out[s]=v
    return out
if __name__=='__main__':
    for n,v in sets().items():
        p=guess(W,[a[0] for a in v]); g=[(int(i)//2,int(i)%2) for i in p.argmax(1)]
        print(f'{n:12} scoring alone',score(list(zip(g,[a[1] for a in v])))); print(f'{"":12} what it says  ',score([(a[3]['key'],a[1]) for a in v]))
