"""Reads keys and tempos from the texts, and picks the parts of the Freesound dataset with the most useful sounds."""
import json,os,re,collections
KEY=re.compile(r'(?<![A-Za-z#])([A-G])\s?(#|b|♯|♭|[- ]?sharp|[- ]?flat)?[ -]*(major|minor|maj|min|Maj|Min|Major|Minor|MAJOR|MINOR|MAJ|MIN)(?![a-z])'); N=dict(C=0,D=2,E=4,F=5,G=7,A=9,B=11)
def key(text):
    f={((N[a]+(1 if (b or '').strip(' -') in('#','♯','sharp') else -1 if b else 0))%12, int(m.lower().startswith('min'))) for a,b,m in KEY.findall(text)}
    return list(f)[0] if len(f)==1 else None
BPM=re.compile(r'(?<![\d.])(\d{2,3}(?:\.\d+)?)[ _-]?bpm|bpm[ :_-]?(\d{2,3})(?!\d)',re.I)
def bpm(text):
    f={float(a or b) for a,b in BPM.findall(text)}; f={x for x in f if 50<=x<=220}; return f.pop() if len(f)==1 else None
c=json.load(open('dl/candidates.json')); known={r['freesound_id'] for r in c}
top=json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'top.json')))
for r in c:
    t=' '.join([r['title'],r['description'],*r['tags']]); r['key']=key(t); r['bpm']=bpm(t)
print('with key',sum(r['key'] is not None for r in c),'uploaders',len({r['username'] for r in c if r['key']}),collections.Counter(r['part'] for r in c if r['key']),'| minor',sum(r['key'][1] for r in c if r['key']),'| bpm',sum(r['bpm'] is not None for r in c),collections.Counter(r['part'] for r in c if r['bpm']))
if __name__=='__main__':
    done=set()
    kind=lambda r: r['t']['kind'] if 'type' in r['why'] else '-'
    count=collections.Counter(map(kind,c)); keys=collections.Counter(r['username'] for r in c if r['key']); users=collections.Counter((r['username'],kind(r)) for r in c); g=collections.defaultdict(list)
    def worth(r):
        w=min(1.5,(500/count[kind(r)])**.6)*users[r['username'],kind(r)]**-.5
        if r['key']: w+=2*keys[r['username']]**-.4
        if r['bpm']: w+=.15
        if 'fsl' in r['why']: w+=1.2
        return w
    for r in c:
        if (r['file'],r['group']) not in done: g[r['file'],r['group'],r['size']].append(r)
    b=0;out=[]
    for k,v in sorted(g.items(),key=lambda x:-sum(map(worth,x[1]))/x[0][2]**.9):
        if b+k[2]>45e9: break
        b+=k[2]; out+=v
    print(b/1e9,'GB',len(out),'sounds',len({r['username'] for r in out}),'uploaders',collections.Counter(r['part'] for r in out),'key',sum(r['key'] is not None for r in out),'fsl',sum('fsl' in r['why'] for r in out),'bpm',sum(r['bpm'] is not None for r in out)); print(collections.Counter(map(kind,out)).most_common())
    for r in out: r['out']=f"dl/fs/{r['freesound_id']}"
    json.dump(out,open('dl/picks.json','w'))
