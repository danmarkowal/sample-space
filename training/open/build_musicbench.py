"""Takes one clip of each of 1,500 songs out of MusicBench."""
import tarfile,os,collections,json,re,time
t0=time.time(); want={}
for l in open('mb_train.json'):
    r=json.loads(l); want.setdefault(r['location'].split('/',1)[-1],r)
n=c=0; os.makedirs('lib/musicbench',exist_ok=True); rows=[]; dirs=collections.Counter(); srcs=set()
p='dl/mb/mb.tar.gz' if os.path.exists('dl/mb/mb.tar.gz') else 'dl/mb/mb.tar.gz.part'
try:
    with tarfile.open(p,'r|gz') as t:
        for m in t:
            if not m.isfile(): continue
            q=m.name.split('/'); dirs['/'.join(q[:-1])]+=1; f=q[-1]; r=want.get(f)
            if r and f[:11] not in srcs and len(rows)<1500:
                srcs.add(f[:11]); open('lib/musicbench/'+f,'wb').write(t.extractfile(m).read())
                rows.append(dict(path='musicbench/'+f,set='musicbench',group=f[:11],key=[{'C':0,'C#':1,'Db':1,'D':2,'D#':3,'Eb':3,'E':4,'F':5,'F#':6,'Gb':6,'G':7,'G#':8,'Ab':8,'A':9,'A#':10,'Bb':10,'B':11}[r['key'][0]],int(r['key'][1]=='minor')],keyprob=r['keyprob'][0],bpm=r['bpm'],caption=r['main_caption']))
            if time.time()-t0>50: break
except Exception as e: print('stopped:',repr(e)[:80])
open('truth/musicbench.jsonl','w').writelines(json.dumps(r)+'\n' for r in rows); print(dirs.most_common(5),len(rows))
