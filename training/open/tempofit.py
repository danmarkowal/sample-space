"""Fits WEIGHTS and NONE in src/analysis/tempo.rs from what `lab tempos` found."""
import json,numpy as np,torch,collections,sys; from tempo import show,judge
torch.set_num_threads(8); L=json.load(open('dl/tempo.json')); f=np.fromfile('dl/tempo.f32','<f4'); at=0; C=19; items=[]; M=0
for x in L:
    n=int(f[at]); a=f[at+1:at+1+n*(C+1)].reshape(n,C+1); at+=1+n*(C+1); items.append(a); M=max(M,n)
X=np.zeros((len(L),M,C),'float32'); B=np.zeros((len(L),M),'float32'); have=np.zeros((len(L),M),bool)
for i,a in enumerate(items): X[i,:len(a)]=a[:,1:]; B[i,:len(a)]=a[:,0]; have[i,:len(a)]=True
true=np.array([x['bpm'] for x in L],'float32'); S=np.array([x['set'] for x in L]); ok=(abs(B/true[:,None]-1)<.012)&have; print(M,{s:round(ok[S==s].any(1).mean(),2) for s in dict.fromkeys(S)})
XT,H,OK=torch.tensor(X),torch.tensor(have),torch.tensor(ok)
SH={'own':2,'cut-own':1,'fstrain':1.5,'cut-fstrain':1,'waivops':.4,'cut-waivops':.3,'musicbench':0}
def fit(tr,steps=250):
    g=collections.Counter((L[i]['set'],L[i]['group']) for i in tr); w=np.array([g[L[i]['set'],L[i]['group']]**-.5 for i in tr]); s=S[tr]
    for k in set(s): w[s==k]*=SH.get(k,0)/w[s==k].sum()
    i=torch.tensor(tr); W=torch.tensor(w/w.mean(),dtype=torch.float32); P=torch.zeros(C+1,requires_grad=True); o=torch.optim.Adam([P],lr=.15); x,h,k=XT[i],H[i],OK[i]
    for e in range(steps):
        s=torch.where(h,x@P[:C],torch.tensor(-1e9)); z=torch.cat([s,P[C].expand(len(i),1)],1); lp=torch.log_softmax(z,1); good=torch.cat([k,~k.any(1,keepdim=True)],1)
        loss=(-torch.logsumexp(torch.where(good,lp,torch.tensor(-1e9)),1)*W).mean()+1e-4*(P**2).sum(); o.zero_grad(); loss.backward(); o.step()
    return P.detach().numpy()
def use(P,te,sure=0.):
    s=np.where(have[te],X[te]@P[:C],-1e9); b=s.argmax(1); r=np.arange(len(te)); top=s[r,b]; e=np.exp(np.clip(s-top[:,None],-60,0)); near=abs(B[te]/np.maximum(B[te][r,b],1)[:,None]-1)<.015; p=(e*near).sum(1)/(e.sum(1)+np.exp(np.clip(P[C]-top,-60,60)))
    return [None if not have[t].any() or q<sure else float(B[t][k]) for t,k,q in zip(te,b,p)],p
if __name__=='__main__':
    packs=sorted({(x['set'].replace('cut-',''),x['group']) for x in L}); rr=np.random.default_rng(0).permutation(len(packs)); fold={p:int(v)%4 for p,v in zip(packs,rr)}; F=np.array([fold[x['set'].replace('cut-',''),x['group']] for x in L]); test=np.isin(S,['fstest','cut-fstest','musicbench'])
    G=[None]*len(L); pr=np.zeros(len(L))
    for k in range(4):
        P=fit(np.where((F!=k)&~test)[0]); te=np.where((F==k)&~test)[0]; g,p=use(P,te)
        for i,q,z in zip(te,g,p): G[i]=q; pr[i]=z
    P=fit(np.where(~test)[0]); te=np.where(test)[0]; g,p=use(P,te)
    for i,q,z in zip(te,g,p): G[i]=q; pr[i]=z
    for s in dict.fromkeys(S):
        i=np.where(S==s)[0]; show(s,[(G[j],true[j]) for j in i])
        for c in(.3,.5): show(f'    at least {c} sure',[(G[j] if pr[j]>=c else None,true[j]) for j in i])
    print(P.round(2)); np.save('dl/tempo.npy',P)
