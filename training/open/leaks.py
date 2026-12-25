"""Lists test sounds that share their audio, Freesound id or uploader with the training sets, for score.py to skip."""
import json,hashlib,os
R=lambda p:[json.loads(l) for l in open(p)]
h=lambda u:'u'+hashlib.md5(u.encode()).hexdigest()[:10]
prints={}; ids=set(); users=set()
for s in('own','fsddev','swapkits','fstrain'):
    for r in R(f'data/{s}/rows.jsonl'): prints.setdefault(r['print'],s)
for r in R('truth/fsddev.jsonl'): ids.add(r['fsid']); users.add(h(r['group']))
for r in R('truth/fs.jsonl'):
    if r['set']!='fstest': ids.add(r['fsid']); users.add(r['group'])
T={r['path']:r for f in('fsdeval','hiphop','swap','nsynth','voices','fs') for r in R(f'truth/{f}.jsonl')}
bad={}
for s in('fsdeval','hiphop','swaphits','nsynth','vocalset','speech','fstest'):
    rows=R(f'data/{s}/rows.jsonl'); a=b=c=0
    for r in rows:
        t=T.get(f"{s}/{r['path']}",{}); x=r['print'] in prints; y=t.get('fsid') in ids if t.get('fsid') else False; u=t.get('group','')if s=='fstest' else h(t.get('group','')); z=u in users
        a+=x;b+=y;c+=z
        if x or y or z: bad[f"{s}/{r['path']}"]=1
    print(s,len(rows),'same audio',a,'same Freesound id',b,'same uploader',c)
json.dump(bad,open('bad.json','w'))
