"""When a key is worth showing: compares ways to tell on loops with and without one. Set PYTHONHASHSEED=0."""
import json,os,sys,numpy as np,collections
from keylab import guess,W,sets
from sklearn.linear_model import LogisticRegression
N=['dur','active','attack','f10','f30','cot','cotr','punch','crest','quiet','slope','centroid','cspread','bl','flat','low','high','cross','notec','pconf','clarity','glide','spread','peaky','entropy','outside','hconf','density','periodicity','irreg','flux','contrast','cuts','width']
def feats(s): 
    r=[json.loads(l) for l in open(f'data/{s}/rows.jsonl')]; f=np.fromfile(f'data/{s}/features.f32','<f4').reshape(len(r),-1); return {x['path']:f[i] for i,x in enumerate(r)}
import re
src=open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../src/analysis/spectrum.rs')).read(); mel=int(re.search(r'MEL_BANDS: usize = (\d+)',src)[1]); off=8*14+mel+10
def row(x,f):
    s=dict(zip(N,f[off:off+34])); c=np.array(x['chroma'][0]); 
    return dict(ton=x['tonality'],peaky=s['peaky'],entropy=s['entropy'],outside=s['outside'],hconf=s['hconf'],flat=s['flat'],high=s['high'],active=s['active'],classes=float((c>.05).sum()))
def data():
    out=[]; D=sets()
    for s,v in D.items():
        F=feats(s); p=guess(W,[a[0] for a in v]).argmax(1)
        for a,q in zip(v,p):
            t=a[1]; d=((q//2)-t[0])%12; ok=(d==0 and q%2==t[1]); near=ok or (q%2!=t[1] and d==(3 if t[1] else 9))
            out.append((s,a[2],row(a[3],F[a[3]['path']]),ok,near,a[3]))
    F=feats('waivops')
    for l in open('data/waivops/rows.jsonl'): x=json.loads(l); out.append(('drumloops',x['path'][:7],row(x,F[x['path']]),False,False,x))
    t={y['path']:y for y in map(json.loads,open('truth/fs.jsonl')) if y.get('expert_nokey')}
    for s in('fstrain','fstest'):
        F=feats(s)
        for l in open(f'data/{s}/rows.jsonl'):
            x=json.loads(l); y=t.get(f"{s}/{x['path']}")
            if y: out.append(('nokey',y['group'],row(x,F[x['path']]),False,False,x))
    # Single hits and noises: a share of everything that's drums or effects by name and isn't a loop.
    rng=np.random.default_rng(0)
    for s in('own','fstrain','fstest','swapkits'):
        F=feats(s); r=[json.loads(l) for l in open(f'data/{s}/rows.jsonl')]; r=[x for x in r if x['name'] in('kick','snare','clap','closed-hat','open-hat','hat','crash','ride','cymbal','percussion','ambience','impact','riser','downlifter') and x['form']!=1 and not x['named_key']]
        for i in rng.permutation(len(r))[:600]: x=r[i]; out.append(('hits '+s,x['pack'],row(x,F[x['path']]),False,False,x))
    return out
if __name__=='__main__':
    d=data(); names=list(d[0][2]); X=np.array([[a[2][k] for k in names] for a in d]); y=np.array([a[4] for a in d]); s=np.array([a[0] for a in d]); print(collections.Counter(s))
    shown=np.array([a[5]['key'] is not None and a[5]['key'][1] is not None and a[5]['key_confidence']>.3 and a[5]['tonality']>.25 for a in d])
    print('now shown:'); [print(f'  {k:10} shown {shown[s==k].mean():.0%}, of those right or relative {y[(s==k)&shown].mean():.0%}') for k in dict.fromkeys(s)]
    can=np.array([a[2]['classes']>=3 and a[2]['entropy']>.45 and np.exp(a[2]['active'])>.7 for a in d]); w=np.array([1/ (s==a).sum()**.6 for a in s]); w[~can]=0; w/=w.mean(); m,sd=X.mean(0),X.std(0); Z=(X-m)/sd; p=np.zeros(len(y))
    g=np.array([hash((a[0],a[1]))%5 for a in d])
    for k in range(5): p[g==k]=LogisticRegression(alpha=3).fit(Z[g!=k],y[g!=k],sample_weight=w[g!=k]).predict_proba(Z[g==k])[:,1]
    p=p*can
    c=LogisticRegression(alpha=3).fit(Z,y,sample_weight=w).coef_[0]; print(dict(zip(names,c.round(2))))
    for cut in(.45,.5):
        print('chance above',cut); [print(f'  {k:10} shown {(p[s==k]>cut).mean():.0%}, of those right or relative {y[(s==k)&(p>cut)].mean() if ((s==k)&(p>cut)).any() else 0:.0%}') for k in dict.fromkeys(s)]
