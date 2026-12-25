"""How many of a sound's 10 nearest in the network's space have the same label. similar.py <network>..."""
import sys; from score import *
def emb(net,f): 
    a=lambda x: np.where(x>0,x,.05*x); r=lambda x,l: x@l[0].T+l[1]
    x=np.clip((f-net.m)*net.s,-5,5).astype('float32'); return r(a(r(a(r(x,net.n['first'])),net.n['second'])),net.n['embed']).astype('float32')
def same(E,lab,grp,rng):
    q=rng.permutation(len(E))[:2500]; d=((E[q]**2).sum(1)[:,None]+(E**2).sum(1)[None]-2*E[q]@E.T)
    d[grp[q][:,None]==grp[None]]=np.inf   # neighbours from another pack or uploader only
    n=np.argpartition(d,10,1)[:,:10]; ok=(lab[n]==lab[q][:,None]).mean(1); by=[ok[lab[q]==l].mean() for l in np.unique(lab[q]) if (lab[q]==l).sum()>=15]; return ok.mean(),np.mean(by)
S={}
r=[json.loads(l) for l in open('data/own/rows.jsonl')]; f=np.fromfile('data/own/features.f32','<f4').reshape(len(r),-1); i=[k for k,x in enumerate(r) if x['name']]
S['your library']=(f[i],np.array([r[k]['name'] for k in i]),np.array([r[k]['pack'] for k in i]))
for s in ('fsdeval','fstest','hiphop'):
    rows,f=load(s); g=np.array([x['t']['group'] if s!='hiphop' else str(k) for k,x in enumerate(rows)]); S[s]=(f,np.array([x['t'].get('label') or x['t']['accept'][0] for x in rows]),g)
for n in sys.argv[1:]:
    net=Net(n); print(f'{n[-26:]:27}'+'  '.join(f'{s} {a:.1%} (by type {b:.1%})' for s,(f,l,g) in S.items() for a,b in [same(emb(net,f),l,g,np.random.default_rng(0))]))
