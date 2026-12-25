"""GiantSteps tracks as loop-length excerpts: up to 5 of 4 to 12 seconds from each."""
import tarfile,io,json,os,glob,random,soundfile as sf,collections
N={'c':0,'c#':1,'db':1,'d':2,'d#':3,'eb':3,'e':4,'f':5,'f#':6,'gb':6,'g':7,'g#':8,'ab':8,'a':9,'a#':10,'bb':10,'b':11}; rows=[]; rng=random.Random(5)
for p in sorted(glob.glob('dl/gs/*.tar')):
    part='gstest' if 'test' in p else 'gstrain'
    with tarfile.open(p) as t:
        items=collections.defaultdict(dict)
        for m in t:
            if m.isfile(): b,e=os.path.basename(m.name).split('.',1); items[b][e]=t.extractfile(m).read()
    first=next(iter(items.values())); print(p,len(items),{k:len(v) for k,v in first.items()})
    for b,x in items.items():
        meta=json.loads(x['json']) if 'json' in x else {}; a=[v for k,v in x.items() if k in('wav','flac','mp3','ogg')]
        if not a: continue
        meta=meta.get('metadata',{}); lab=str(meta.get('targets',{}).get('key')); grp=meta.get('group',b); q=lab.lower().replace('major','maj').replace('minor','min').split()
        if len(q)<2 or q[0] not in N or q[1][:3] not in('maj','min'): continue
        y,sr=sf.read(io.BytesIO(a[0])); os.makedirs(f'lib/{part}',exist_ok=True)
        for k in range(6):
            n=int(sr*rng.choice([4,6,8,12])); s=rng.randrange(max(1,len(y)-n)); f=f'{b}-{k}.wav'; sf.write(f'lib/{part}/{f}',y[s:s+n],sr,subtype='PCM_16')
            rows.append(dict(path=f'{part}/{f}',set=part,group=grp,key=[N[q[0]],int(q[1][:3]=='min')]))
open('truth/gs.jsonl','w').writelines(json.dumps(r)+'\n' for r in rows); print(len(rows),collections.Counter((r['set'],r['key'][1]) for r in rows))
