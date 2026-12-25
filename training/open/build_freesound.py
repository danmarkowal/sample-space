"""The Freesound part: lib/fstrain and lib/fstest, by uploader, with experts' annotations where there are any."""
import json,os,re,hashlib,collections,zipfile,sys,glob
sys.argv=['x']; import importlib.util
sp=importlib.util.spec_from_file_location('p2',os.path.join(os.path.dirname(os.path.abspath(__file__)),'pick2.py')); P=importlib.util.module_from_spec(sp); sp.loader.exec_module(P)
ann=collections.defaultdict(list); z=zipfile.ZipFile('fsl_ann/a.zip')
for n in z.namelist():
    if n.endswith('.json'): ann[int(n.split('sound-')[1][:-5])].append(json.loads(z.read(n)))
N={'c':0,'c#':1,'db':1,'d':2,'d#':3,'eb':3,'e':4,'f':5,'f#':6,'gb':6,'g':7,'g#':8,'ab':8,'a':9,'a#':10,'bb':10,'b':11}
def expert(a):
    a=[x for x in a if not x.get('discard')]
    if not a: return {}
    o={}
    keys={(N[x['key'].lower()],int(x['mode']=='min')) for x in a if x['key'].lower() in N and x['mode'] in('maj','min')}
    if len(keys)==1: o['expert_key']=keys.pop()
    b={float(x['bpm']) for x in a if re.fullmatch(r'\d+(\.\d+)?',str(x['bpm'])) and x.get('defined_tempo',True) and x.get('well_cut')}
    if len(b)==1: o['expert_bpm']=b.pop()
    r={tuple(k for k,v in x['instrumentation'].items() if v) for x in a}
    if len(r)==1: o['roles']=r.pop()
    if all(x['key'].lower()=='none' for x in a): o['expert_nokey']=True
    return o
seen=set(); out=[]; sig={b'fLaC':'.flac',b'RIFF':'.wav',b'OggS':'.ogg',b'FORM':'.aif'}
for f in ('dl/picks.json',):
    for r in json.load(open(f)):
        i=r['freesound_id']; b=f'dl/fs/{i}.bin'
        if i in seen or not os.path.exists(b): continue
        seen.add(i); head=open(b,'rb').read(4); ext=sig.get(head,'.mp3'); s='fs'+r['part']; g='u'+hashlib.md5(r['username'].encode()).hexdigest()[:10]
        name=P.collections and re.sub(r'[/\\:\x00\n]',' ',r['title']).strip('. ')[:100]
        p=f'{s}/{g}/{name} [{i}]{ext}'; os.makedirs(os.path.dirname('lib/'+p),exist_ok=True)
        if not os.path.exists('lib/'+p): os.link(b,'lib/'+p)
        t=' '.join([r['title'],r['description'],*r['tags']]); e=expert(ann[i]) if i in ann else {}
        out.append(dict(path=p,set=s,group=g,fsid=i,label=r['t']['kind'],typed='type' in r['why'],key=P.key(t),bpm=P.bpm(t),license=r['license'],**e))
acc=json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'accept.json')))
for x in out: x['accept']=acc.get(x['label'],[x['label']]) if x['typed'] else []
open('truth/fs.jsonl','w').writelines(json.dumps(r)+'\n' for r in out)
print(len(out),collections.Counter(r['set'] for r in out),'expert key',sum('expert_key' in r for r in out),'expert bpm',sum('expert_bpm' in r for r in out),'roles',collections.Counter(r['roles'] for r in out if 'roles' in r).most_common(6))
