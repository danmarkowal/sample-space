"""Scores keys: exact, relative, a fifth off, and the usual weighted score."""
import json,collections,sys
def score(pairs):
    c=collections.Counter()
    for f,t in pairs:
        if f is None or f[1] is None: c['root' if f and f[0]==t[0] else 'none']+=1; continue
        d=(f[0]-t[0])%12; c['exact' if d==0 and f[1]==t[1] else 'relative' if f[1]!=t[1] and d==(3 if t[1] else 9) else 'fifth' if f[1]==t[1] and d in(5,7) else 'parallel' if d==0 else 'other']+=1
    n=max(1,sum(c.values())); mirex=(c['exact']+.5*c['fifth']+.3*c['relative']+.2*c['parallel'])/n
    return f"{n:5} "+', '.join(f'{k} {c[k]/n:.0%}' for k in('exact','relative','fifth','parallel','other','root','none'))+f' | weighted {mirex:.0%}'
if __name__=='__main__':
    t={json.loads(l)['path'].split('/',1)[1]:json.loads(l) for l in open('truth/musicbench.jsonl')}; rows=[json.loads(l) for l in open('data/musicbench/rows.jsonl')]
    for lo in (0,.8,.9): print('musicbench, label at least',lo,'sure:',score([(r['key'],t[r['path']]['key']) for r in rows if t[r['path']]['keyprob']>=lo]))
    m=[r for r in rows if t[r['path']]['key'][1]==1]; print('minor',score([(r['key'],t[r['path']]['key']) for r in m])); m=[r for r in rows if t[r['path']]['key'][1]==0]; print('major',score([(r['key'],t[r['path']]['key']) for r in m]))
