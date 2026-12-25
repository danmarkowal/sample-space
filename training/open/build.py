"""Unpacks the ready-made sets into lib/<set>/<group>/ and writes truth/<set>.jsonl."""
import sys, os, io, json, csv, re, glob, collections, tarfile, random
import numpy as np, soundfile as sf, pyarrow.parquet as pq
import concurrent.futures as cf
which=sys.argv[1]; os.makedirs('truth',exist_ok=True); rows=[]
def put(set_,group,name,data=None,rate=None,raw=None,ext='.wav',**truth):
    safe=lambda s: re.sub(r'[/\\:\x00]','-',s).strip('. ')[:120] or 'x'
    p=os.path.join('lib',set_,safe(group),safe(name)+ext); os.makedirs(os.path.dirname(p),exist_ok=True)
    if raw is not None: open(p,'wb').write(raw)
    else: sf.write(p,data,rate,subtype='PCM_16')
    rows.append(dict(path=p[4:],set=set_,group=group,**truth))
rng=random.Random(1)
if which=='hiphop':
    names=['808S','CLAPS','CYMBALS','HITHATS','KICKS','OPENHATS','SNARES']
    ok={'808S':['sub','bass','kick'],'CLAPS':['clap'],'CYMBALS':['crash','ride','cymbal'],'HITHATS':['closed-hat','open-hat','hat'],'KICKS':['kick'],'OPENHATS':['open-hat'],'SNARES':['snare']}
    t=pq.read_table('dl/hiphop/a.parquet').to_pylist(); per=collections.Counter(); rng.shuffle(t)
    for i,r in enumerate(t):
        l=names[r['label']]; per[l]+=1
        if per[l]<=700: put('hiphop',l,r['audio']['path'][:-4],raw=r['audio']['bytes'],ext='.mp3',accept=ok[l],form=0)
elif which=='nsynth':
    ok={'bass':['bass','sub','synth'],'brass':['orchestral'],'flute':['orchestral'],'guitar':['guitar'],'keyboard':['keys'],'mallet':['keys','percussion'],'organ':['keys'],'reed':['orchestral'],'string':['orchestral'],'synth_lead':['synth'],'vocal':['sung','vocal','chop']}
    f=pq.ParquetFile('dl/nsynth/test.parquet')
    for b in f.iter_batches(256):
        for r in b.to_pylist():
            fam=r['instrument_family_str']; src=r['instrument_source_str']; a=ok[fam]
            if src=='synthetic' : a=a+['synth']
            put('nsynth',r['instrument_str'],r['note_str'],np.array(r['audio']['array'],'float32'),r['sample_rate'],accept=a,form=0,pitch=r['pitch'],family=fam)
elif which=='voices':
    for p in ('a','b'):
        t=pq.read_table(f'dl/vocalset/{p}.parquet').to_pylist(); rng.shuffle(t)
        for i,r in enumerate(t[:450]):
            put('vocalset',f"{p}{r['label']}",f'{p}{i}',raw=r['audio']['bytes'],accept=['sung'])
    t=pq.read_table('dl/speech/a.parquet').to_pylist(); rng.shuffle(t)
    for r in t[:900]:
        x,sr=sf.read(io.BytesIO(r['audio']['bytes'])); n=rng.choice([.6,1,1.5,2.5,4,8]); s=rng.randrange(max(1,int(len(x)-n*sr))); x=x[s:s+int(n*sr)]
        if np.sqrt((x**2).mean())<.01: continue
        put('speech',str(r['speaker_id']),r['id'],x,sr,accept=['spoken'])
elif which in ('fsdeval','fsddev'):
    part=which[3:]
    ok={'Bass_drum':['kick'],'Snare_drum':['snare','fill'],'Hi-hat':['hat','closed-hat','open-hat'],'Crash_cymbal':['crash','cymbal'],'Cymbal':['cymbal','crash','ride'],
        'Cowbell':['percussion'],'Tambourine':['percussion'],'Tabla':['percussion'],'Rattle_(instrument)':['percussion'],'Finger_snapping':['percussion','clap'],'Clapping':['clap'],'Gong':['cymbal','crash','percussion','impact'],
        'Drum_kit':['drum-loop','break','top-loop','fill'],'Bass_guitar':['bass','sub'],'Acoustic_guitar':['guitar'],'Electric_guitar':['guitar'],'Guitar':['guitar'],
        'Piano':['keys'],'Organ':['keys'],'Glockenspiel':['keys'],'Marimba_and_xylophone':['keys'],'Keyboard_(musical)':['keys','synth'],
        'Bowed_string_instrument':['orchestral'],'Trumpet':['orchestral'],'Brass_instrument':['orchestral'],'Wind_instrument_and_woodwind_instrument':['orchestral'],
        'Female_singing':['sung'],'Male_singing':['sung'],'Female_speech_and_woman_speaking':['spoken'],'Male_speech_and_man_speaking':['spoken'],'Conversation':['spoken'],
        'Boom':['impact'],'Explosion':['impact'],'Rain':['ambience'],'Ocean':['ambience'],'Wind':['ambience'],'Traffic_noise_and_roadway_noise':['ambience'],'Waves_and_surf':['ambience'],'Whoosh_and_swoosh_and_swish':['effect','riser','downlifter','reverse']}
    broad={'Music','Musical_instrument','Percussion','Drum','Plucked_string_instrument','Human_voice','Speech','Singing','Mallet_percussion','Hands','Human_group_actions','Explosion','Guitar','Wind_instrument_and_woodwind_instrument','Brass_instrument','Bowed_string_instrument','Cymbal','Keyboard_(musical)','Ocean','Water','Motor_vehicle_(road)','Vehicle','Thunderstorm','Wood','Domestic_sounds_and_home_sounds','Drum_kit','Wild_animals','Animal','Bird','Tap','Rattle'}
    info=json.load(open(glob.glob(f'dl/fsd/metadata_{part}_clips*')[0])) if glob.glob(f'dl/fsd/metadata_{part}_clips*') else {}
    truth={}
    for r in csv.DictReader(open(f'dl/fsd/ground_truth_{part}.csv')):
        L=r['labels'].split(','); known=[l for l in L if l in ok]
        if not known or [l for l in L if l not in ok and l not in broad]: continue
        fine=[l for l in known if l not in broad] or known
        groups={ok[l][0] for l in fine}
        if len(groups)>1 and not all(ok[l][0]==ok[fine[0]][0] for l in fine): continue
        truth[r['fname']]=(fine[0],ok[fine[0]])
    print(len(truth),collections.Counter(v[0] for v in truth.values())); cap=collections.Counter()
    files=sorted(glob.glob(f'dl/fsd/data_{part}*.parquet'))
    for p in files:
        for b in pq.ParquetFile(p).iter_batches(128):
            for r in b.to_pylist():
                m=re.match(r'.*/(\d+)_(\d+)\.',r['name'])
                if not m or m[2]!='0' or m[1] not in truth: continue
                l,a=truth[m[1]]; 
                if cap[l]>=(150 if part=='eval' else 350): continue
                cap[l]+=1; x,sr=sf.read(io.BytesIO(r['audio']))
                a=list(a)
                if len(x)/sr>2 and a[0] in ('kick','snare','hat','cymbal','crash','percussion'): a+=['drum-loop','break','top-loop','fill']
                put(which,info.get(m[1],{}).get('uploader','unknown'),f'{l} {m[1]}',x,sr,accept=a,label=l,fsid=int(m[1]))
open(f'truth/{which}.jsonl','w').writelines(json.dumps(r)+'\n' for r in rows)
print(which,len(rows),'files',len({r['group'] for r in rows}),'groups')
