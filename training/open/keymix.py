"""Tries how much each collection should count for the key profiles in src/analysis/key.rs; saves each to dl/keymix-*.npy."""
import sys; from keytrain import *; import keytrain
D={k:[(*a,k) for a in v] for k,v in sets().items()}; train=[k for k in D if k not in('gstest','fstest')]; allv=[a for s in train for a in D[s]]
packs=sorted({(a[4],a[2]) for a in allv}); r=np.random.default_rng(0); fold={p:int(x)%4 for p,x in zip(packs,r.permutation(len(packs)))}
def wfit(v,share,major,steps=500,l2=2e-4):
    X=torch.tensor(x24([a[0] for a in v]),dtype=torch.float32); y=torch.tensor([a[1][0]*2+a[1][1] for a in v]); g=collections.Counter((a[4],a[2]) for a in v)
    w=np.array([g[a[4],a[2]]**-.3*(major if a[1][1]==0 and a[4]=='own' else 1) for a in v]); src=np.array([a[4] for a in v])
    for s in set(src): w[src==s]*=share.get(s,1)/w[src==s].sum()
    w=torch.tensor(w/w.mean(),dtype=torch.float32); P=torch.zeros(2,37,requires_grad=True); o=torch.optim.Adam([P],lr=.08)
    for k in range(steps):
        s=torch.einsum('nrk,mk->nrm',X,P).reshape(len(v),24); l=(torch.nn.functional.cross_entropy(s,y,reduction='none')*w).mean()+l2*(P**2).sum(); o.zero_grad(); l.backward(); o.step()
    return P.detach().numpy().astype('float64')
def ex(p): return np.mean([a==b for a,b in p]) if p else 0
def wt(p): return float(score(p).split('weighted')[1].strip(' %'))
for share,major in (({'own':1,'musicbench':0,'gstrain':0,'fstrain':0},3),({'own':3,'musicbench':1,'gstrain':1,'fstrain':1},3),({'own':3,'musicbench':1,'gstrain':1,'fstrain':1},2),({'own':3,'musicbench':1,'gstrain':1,'fstrain':1},1.3),({'own':1,'musicbench':1,'gstrain':1,'fstrain':1},2),({'own':2,'musicbench':.5,'gstrain':1,'fstrain':1},1.5)):
    res=collections.defaultdict(list)
    for k in range(4):
        w=wfit([a for a in allv if fold[a[4],a[2]]!=k and share[a[4]]>0],share,major)
        for s in train:
            x=[a for a in D[s] if fold[a[4],a[2]]==k]; res[s]+=test(w,x) if x else []
    w=wfit([a for a in allv if share[a[4]]>0],share,major)
    for s in('gstest','fstest'): res[s]=test(w,D[s])
    print(list(share.values()),major,' '.join(f'{s} {ex(res[s]):.0%}/{wt(res[s]):.0f}' for s in (*train,'gstest','fstest'))); np.save(f"dl/keymix-{'-'.join(map(str,share.values()))}-{major}.npy",w)
print('shipped now',' '.join(f'{s} {ex(test(W,D[s])):.0%}/{wt(test(W,D[s])):.0f}' for s in (*train,'gstest','fstest')),{s:len(D[s]) for s in D})
