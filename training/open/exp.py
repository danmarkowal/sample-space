"""exp.py <name> <varied share> <set>...: trains on those sets, writes nets/<name>.json"""
import sys,os,time; sys.path.insert(0,os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import train,numpy as np
import json
o=json.loads(os.environ.get('SET','{}'))
for k,v in o.items():
    if k not in('epochs','seed'): setattr(train,k,v)
train.learn.__defaults__=(o.get('seed',0),o.get('epochs',40))
name,varied,*S=sys.argv[1:]; train.VARIED=float(varied); os.makedirs('nets',exist_ok=True); t=time.time()
d=train.Data([f'sets/{s}' for s in S]); train.train(d,f'nets/{name}.json'); print(name,d.count,round(time.time()-t),'s')
