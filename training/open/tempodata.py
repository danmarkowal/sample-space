"""Lists loops with a known tempo, and writes cut versions of some."""
import json,os,random,re,sys,numpy as np,soundfile as sf,concurrent.futures as cf
rng=random.Random(2); t={y['path']:y for y in map(json.loads,open('truth/fs.jsonl'))}; w={y['path']:y for y in map(json.loads,open('truth/waivops.jsonl'))}; m={y['path']:y for y in map(json.loads,open('truth/musicbench.jsonl'))}
L=[]; own=os.path.abspath(sys.argv[1])
for l in open('data/own/rows.jsonl'):
    x=json.loads(l)
    if x['named_bpm'] and x['form']==1 and x['duration']>1: L.append(dict(root=own,path=x['path'],bpm=x['named_bpm'],set='own',group=x['pack']))
for s in('fstrain','fstest'):
    for l in open(f'data/{s}/rows.jsonl'):
        x=json.loads(l); y=t.get(f"{s}/{x['path']}")
        if y and (y.get('expert_bpm') or y.get('bpm')) and 1<x['duration']<60: L.append(dict(root=os.getcwd()+'/lib',path=f"{s}/{x['path']}",bpm=y.get('expert_bpm') or y['bpm'],set=s,group=y['group'],expert=bool(y.get('expert_bpm'))))
for p,y in w.items(): L.append(dict(root=os.getcwd()+'/lib',path=p,bpm=y['bpm'],set='waivops',group=y['group']))
for p,y in m.items(): L.append(dict(root=os.getcwd()+'/lib',path=p,bpm=y['bpm'],set='musicbench',group=y['group']))
def cut(a):
    i,r=a
    try:
        x,sr=sf.read(os.path.join(r['root'],r['path']),dtype='float32',frames=int(48000*30)); q=random.Random(i); n=len(x); a=int(n*q.choice([0,0,.02,.07])*q.random()); b=int(n*(1-q.uniform(.02,.3)))
        if (b-a)/sr<2: return None
        p=f'cuts/{i}.wav'; sf.write('lib/'+p,x[a:b],sr,subtype='PCM_16'); return dict(r,root=os.getcwd()+'/lib',path=p,set='cut-'+r['set'])
    except Exception: return None
os.makedirs('lib/cuts',exist_ok=True); o=[x for x in L if x['set']=='own']; pick=rng.sample(o,1300)+[x for x in L if x['set'] in('fstrain','fstest','waivops')]
with cf.ThreadPoolExecutor(8) as ex: L+=[x for x in ex.map(cut,enumerate(pick)) if x]
import collections; print(collections.Counter(x['set'] for x in L))
json.dump(L,open('dl/tempo.json','w')); open('dl/tempo.txt','w').writelines(os.path.join(x['root'],x['path'])+'\n' for x in L)
