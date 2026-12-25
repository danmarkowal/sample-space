"""Fits the key profiles, and tests them on collections they were not learned from."""
import json,os,sys,numpy as np,torch,collections
from keylab import sets,x24,guess,W,score
torch.set_num_threads(6)
def fit(v,l2=2e-4,boost=None,steps=1500,balance=True):
    X=torch.tensor(np.stack([x24([a[0]])[0] for a in v]) if False else x24([a[0] for a in v]),dtype=torch.float32); y=torch.tensor([a[1][0]*2+a[1][1] for a in v])
    g=collections.Counter((a[4],a[2]) for a in v); w=np.array([g[a[4],a[2]]**-.5 for a in v]); 
    m=np.array([a[1][1] for a in v])
    if balance: # major and minor count the same within every collection
        for s in {a[4] for a in v}:
            for k in (0,1):
                i=np.array([a[4]==s and a[1][1]==k for a in v]); 
                if i.any(): w[i]*=len(v)/w[i].sum()/2
            i=np.array([a[4]==s for a in v]); w[i]*=SHARE.get(s,1)
    w=torch.tensor(w/w.mean(),dtype=torch.float32); P=torch.zeros(2,37,requires_grad=True); o=torch.optim.Adam([P],lr=.05)
    for k in range(steps):
        s=torch.einsum('nrk,mk->nrm',X,P).reshape(len(v),24); loss=(torch.nn.functional.cross_entropy(s,y,reduction='none')*w).mean()+l2*(P**2).sum()
        o.zero_grad(); loss.backward(); o.step()
    return P.detach().numpy().astype('float64')
SHARE={'own':1,'musicbench':.7,'gstrain':.7,'fstrain':1}
def test(w,v):
    p=guess(w,[a[0] for a in v]); return [((int(i)//2,int(i)%2),a[1]) for i,a in zip(p.argmax(1),v)]
if __name__=='__main__':
    D={k:[(*a,k) for a in v] for k,v in sets().items() if len(v)>20}
    print({k:(len(v),sum(a[1][1]==0 for a in v)) for k,v in D.items()})
    print('now:');  [print(f'  {k:11}',score(test(W,v))) for k,v in D.items()]
    train=[k for k in D if k not in('gstest','fstest')]
    print('each collection scored by profiles learned from the others only:')
    for k in D:
        w=fit([a for s in train if s!=k and not(s[:2]==k[:2]) for a in D[s]]); print(f'  {k:11}',score(test(w,D[k])))
    print('learned from every training collection, whole packs held out in 5 parts; the two tests are never learned from:')
    r=np.random.default_rng(0); allv=[a for s in train for a in D[s]]; packs=sorted({(a[4],a[2]) for a in allv}); f={p:i%5 for i,p in enumerate(r.permutation(len(packs)))} ; fold={p:int(x)%5 for p,x in zip(packs,r.permutation(len(packs)))}
    res=collections.defaultdict(list)
    for k in range(5):
        w=fit([a for a in allv if fold[a[4],a[2]]!=k])
        for a in allv:
            if fold[a[4],a[2]]==k: res[a[4]].append(a)
        for s in train:
            x=[a for a in D[s] if fold[a[4],a[2]]==k]; res['r',s]+=test(w,x) if x else []
    for s in train: print(f'  {s:11}',score(res['r',s]))
    w=fit(allv)
    for s in ('gstest','fstest'):
        if s in D: print(f'  {s:11}',score(test(w,D[s])))
    np.save('dl/keys.npy',w)
