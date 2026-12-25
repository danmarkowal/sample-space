"""Scores tempos: right, half, double, or wrong."""
import json,sys,collections,numpy as np
def judge(found,true):
    if found is None: return 'none'
    r=found/true
    for name,x in(('right',1),('double',2),('half',.5),('triplet',1.5),('triplet',2/3),('triplet',.75),('triplet',4/3)):
        if abs(r/x-1)<.02: return name if name=='right' else name
    return 'wrong'
def show(title,pairs):
    c=collections.Counter(judge(a,b) for a,b in pairs); n=max(1,len(pairs)); print(f'{title:34}{n:5}  '+', '.join(f'{k} {c[k]/n:.0%}' for k in('right','half','double','triplet','wrong','none')))
if __name__=='__main__':
    t={}
    for l in open('truth/waivops.jsonl'): r=json.loads(l); t[r['path'].split('/',1)[1]]=r
    rows=[json.loads(l) for l in open('data/waivops/rows.jsonl')]
    show('waivops',[(r['bpm'],t[r['path']]['bpm']) for r in rows])
    for g in sorted({v['group'] for v in t.values()}): show(g,[(r['bpm'],t[r['path']]['bpm']) for r in rows if t[r['path']]['group']==g])
    print([(round(r['duration'],2),t[r['path']]['bpm'],round(r['duration']*t[r['path']]['bpm']/60,2),r['bpm']) for r in rows if judge(r['bpm'],t[r['path']]['bpm'])!='right'][:14])
    print([(round(r['duration'],2),t[r['path']]['bpm'],round(r['duration']*t[r['path']]['bpm']/60,2),r['bpm']) for r in rows][::20])
