"""Splits finished sets into collections for training and for testing, with truth.json for what people heard."""
import json,os,re,sys,hashlib,glob,numpy as np,collections
truth={}
for t in glob.glob('truth/*.jsonl'):
    for l in open(t): r=json.loads(l); truth[r['path']]=r
half=lambda s: int(hashlib.md5(s.encode()).hexdigest(),16)%2
def split(src,parts,human,copies=True):
    d=f'data/{src}'; rows=[json.loads(l) for l in open(d+'/rows.jsonl')]; n=len(rows)
    load=lambda f: np.fromfile(f'{d}/{f}','<f4')
    F=load('features.f32').reshape(n,-1); S=load('support.f32').reshape(n,-1); V=load('varied.f32').reshape(-1,n,F.shape[1]) if os.path.exists(d+'/varied.f32') else None
    D=np.load(d+'/described.npz') if os.path.exists(d+'/described.npz') else None; at={p:i for i,p in enumerate(D['paths'])} if D is not None else None; X=D['described'] if D is not None else None; R=D['readable'] if D is not None else None
    for name,keep in parts.items():
        i=[k for k,r in enumerate(rows) if keep(r,truth.get(f"{src}/{r['path']}"))]; o='sets/'+name; os.makedirs(o,exist_ok=True)
        with open(o+'/rows.jsonl','w') as f:
            for k in i:
                r=dict(rows[k]); t=truth.get(f"{src}/{r['path']}") or {}; r['pack']=('u'+hashlib.md5(t['group'].encode()).hexdigest()[:10] if src=='fsddev' and t else t.get('group')) or (os.path.dirname(r['path']) if src=='swapkits' else r['pack']); r['truth']=t; f.write(json.dumps(r)+'\n')
        F[i].tofile(o+'/features.f32'); S[i].tofile(o+'/support.f32'); open(o+'/kinds.json','w').write(open(d+'/kinds.json').read())
        if V is not None: V[:,i].tofile(o+'/varied.f32')
        if D is not None:
            j=np.array([at.get(rows[k]['path'],-1) for k in i]); np.savez(o+'/described.npz',paths=np.array([rows[k]['path'] for k in i]),described=X[j],readable=(j>=0)&R[j])
        if os.path.exists(d+'/voices.npz'): open(o+'/voices.npz','wb').write(open(d+'/voices.npz','rb').read())
        if human: json.dump({rows[k]['path']:truth[f"{src}/{rows[k]['path']}"]['accept'] for k in i if f"{src}/{rows[k]['path']}" in truth},open(o+'/truth.json','w'))
        print(name,len(i),'files',len({json.loads(l)['pack'] for l in open(o+'/rows.jsonl')}),'packs')
def folds():
    c=collections.Counter(json.loads(l)['pack'] for l in open('data/own/rows.jsonl')); load=[0]*4; f={}
    for p,n in sorted(c.items(),key=lambda x:(-x[1],x[0])): f[p]=int(np.argmin(load)); load[f[p]]+=n
    return f
FOLD=folds()
if __name__=='__main__':
    ev={json.loads(l)['group'] for l in open('truth/fsdeval.jsonl')}
    info=json.load(open(glob.glob('dl/fsd/metadata_dev_clips*')[0]))
    # Non-commercial and Sampling+ sounds are left out: nothing that ships is made from them.
    free=lambda t: not re.search(r'nc|sampling',info[str(t['fsid'])]['license'].split('/licenses/')[-1])
    todo=dict(fsddev=lambda: split('fsddev',{'fsddev':lambda r,t: t is not None and t['group'] not in ev and free(t)},True), fsdeval=lambda: split('fsdeval',{'test-fsd50k':lambda r,t: t is not None},True),
      hiphop=lambda: split('hiphop',{'test-hiphop':lambda r,t: t is not None},True), swaphits=lambda: split('swaphits',{'test-swap':lambda r,t: t is not None},True), swapkits=lambda: split('swapkits',{'swapkits':lambda r,t: True},False),
      own=lambda: split('own',{'own-a':lambda r,t: FOLD[r['pack']]!=0,'own-b':lambda r,t: FOLD[r['pack']]==0},False),
      nsynth=lambda: split('nsynth',{'nsynth':lambda r,t: half(t['group'])==0,'test-nsynth':lambda r,t: half(t['group'])==1},True),
      vocalset=lambda: split('vocalset',{'vocalset':lambda r,t: t['group'][0]=='a','test-vocalset':lambda r,t: t['group'][0]=='b'},True),
      speech=lambda: split('speech',{'speech':lambda r,t: half(t['group'])==0,'test-speech':lambda r,t: half(t['group'])==1},True),
      fstrain=lambda: split('fstrain',{'freesound':lambda r,t: t is not None and t['license'] in (0,1,2)},False), fstest=lambda: split('fstest',{'test-freesound':lambda r,t: t is not None},False))
    for s in sys.argv[1:]: todo[s]()
