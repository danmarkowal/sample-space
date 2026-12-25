"""Unpacks SwapHits, SwapKits and WaivOps. build_kits.py <lab>"""
import tarfile,os,re,json,subprocess,sys,collections,random
LAB=sys.argv[1]
def unpack(tar,to,want,limit=10**9,mode='r'):
    os.makedirs(to,exist_ok=True); n=0
    try:
        with tarfile.open(tar,mode) as t:
            for m in t:
                if m.isfile() and want(m.name) and n<limit:
                    m.name=m.name.lstrip('/'); t.extract(m,to,filter='data'); n+=1
    except (EOFError,tarfile.ReadError) as e: print(tar,'cut off as expected:',type(e).__name__)
    return n
audio=lambda n: n.lower().endswith(('.wav','.aif')) and not os.path.basename(n).startswith('.')
print(unpack('dl/oneshots/oneshots.tar','lib/swaphits',audio),unpack('dl/kits/kits.tar','lib/swapkits',audio))
rows=[]
for s in('swaphits','swapkits'):
    p=[os.path.relpath(os.path.join(d,f),'lib/'+s) for d,_,fs in os.walk('lib/'+s) for f in fs]
    r=subprocess.run([LAB,'names'],input='\n'.join('x/'+q for q in p)+'\n',text=True,capture_output=True,check=True).stdout.splitlines()
    c=collections.Counter()
    for q,h in zip(p,map(json.loads,r)):
        k=h['kind']; c[k]+=1
        if not k: continue
        acc={'hat':['hat','closed-hat','open-hat'],'cymbal':['cymbal','crash','ride'],'drums':None,'vocal':['vocal','sung','spoken','chop','vocoder'],'melodic':['melodic','synth','keys','guitar','orchestral','bass'],'effect':['effect','riser','downlifter','impact','reverse','ambience'],'sub':['sub','bass','kick'],'bass':['bass','sub','synth']}.get(k,[k])
        if acc: rows.append(dict(path=f'{s}/{q}',set=s,group='/'.join(q.split('/')[:-1]),accept=acc,label=k))
    print(s,len(p),c.most_common(12))
open('truth/swap.jsonl','w').writelines(json.dumps(r)+'\n' for r in rows)
rows=[]
for w in('waivtr9','waivpop','waivtrp','waivlofi'):
    print(w,unpack(f'dl/{w}/w.tar.gz','lib/waivops/'+w,audio,70,'r|gz'))
    for f in os.listdir('lib/waivops/'+w):
        m=re.match(r'(\d+)bpm',f)
        if m: rows.append(dict(path=f'waivops/{w}/{f}',set='waivops',group=w,accept=['drum-loop','break','top-loop'],form=1,bpm=float(m[1])))
open('truth/waivops.jsonl','w').writelines(json.dumps(r)+'\n' for r in rows)
