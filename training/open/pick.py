"""Chooses Freesound sounds a sample library could hold, with what their titles and tags say they are."""
import json,os,re,subprocess,sys,collections,random,csv,zipfile,hashlib,glob
LAB=sys.argv[1]; rng=random.Random(3)
rows=[]
for f in ('dl/freesound.jsonl','dl/freesound2.jsonl'):
    try:
        for l in open(f):
            try: rows.append(json.loads(l))
            except ValueError: pass
    except FileNotFoundError: pass
seen=set(); rows=[r for r in rows if not (r['freesound_id'] in seen or seen.add(r['freesound_id']))]
clean=lambda s: re.sub(r'[/\\:\x00\n]',' ',s).strip('. ') or 'x'
def ask(paths): return [json.loads(l) for l in subprocess.run([LAB,'names'],input='\n'.join(paths)+'\n',text=True,capture_output=True,check=True).stdout.splitlines()]
title=ask(['x/'+clean(r['title'])+'.wav' for r in rows]); tags=ask(['x/'+clean(' '.join(r['tags']))+'.wav' for r in rows])
MUSIC=set('drum drums loop loops synth sample samples beat beats 808 909 oneshot one-shot bpm percussion kick snare hihat hi-hat clap techno house dubstep hip-hop hiphop trap electronic edm bass music musical melody chord note acoustic instrument dnb drum-and-bass trance producer production single-note multisample guitar piano vocal vocals vox acapella riser transition fx sfx impact downlifter synthesizer analog moog roland korg ableton fl-studio reaktor massive serum soundfont'.split())
fsl={int(n.split('sound-')[1][:-5]) for n in zipfile.ZipFile('fsl_ann/a.zip').namelist() if n.endswith('.json')}
evalu={v.get('uploader') for v in json.load(open('dl/fsd/metadata_eval_clips_info_FSD50K.json')).values()}
top=json.loads(open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'top.json')).read())
out=[]
for r,t,g in zip(rows,title,tags):
    r.update(t=t,g=g); own=r['freesound_id'] in fsl; music=len(MUSIC&{x.lower() for x in r['tags']})
    # NC and Sampling+ sounds can be listened to for testing, but nothing that ships is made from them.
    r['free']=r['license'] in (0,1,2)
    h=int(hashlib.md5(r['username'].encode()).hexdigest(),16)%100
    r['part']='test' if (own or r['username'] in evalu or h<20) else 'train'
    r['why']=[]
    if own: r['why'].append('fsl')
    if t['kind'] and (g['kind'] and top[t['kind']]==top[g['kind']] or music): r['why'].append('type')
    if t['key'] and t['key'][1] is not None and music: r['why'].append('key')
    if t['bpm'] and (music or 'loop' in r['title'].lower()): r['why'].append('bpm')
    if r['why'] and (r['free'] or r['part']=='test'): out.append(r)
print(len(rows),'sounds,',len(out),'candidates from',len({r['username'] for r in out}),'uploaders'); print('licence',collections.Counter(r['license'] for r in rows))
for p in ('train','test'): 
    o=[r for r in out if r['part']==p]; print(p,len(o),'uploaders',len({r['username'] for r in o}),collections.Counter(w for r in o for w in r['why']),collections.Counter(r['t']['kind'] for r in o if 'type' in r['why']).most_common())
json.dump(out,open('dl/candidates.json','w'))
