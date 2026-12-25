"""Titles, tags, uploaders and licences of all Freesound rows, plus where each row group's audio is."""
import json, sys, time, concurrent.futures as cf, urllib.request, fsspec, pyarrow.parquet as pq
R='https://huggingface.co/datasets/benjamin-paine/freesound-laion-640k/resolve/main/'
req=urllib.request.Request('https://huggingface.co/api/datasets/benjamin-paine/freesound-laion-640k/tree/main/data?limit=1000',headers={'User-Agent':'curl/8'})
files=[x['path'] for x in json.load(urllib.request.urlopen(req)) if x['path'].endswith('.parquet')]
if len(sys.argv)>2: files=[f'data/train-{i:05d}-of-01352.parquet' for i in range(int(sys.argv[2]),1352)]
print(len(files),files[-1],flush=True)
def one(p):
    for t in range(6):
        try:
            f=pq.ParquetFile(fsspec.open(R+p,block_size=1<<19).open()); m=f.metadata; out=[]
            for g in range(m.num_row_groups):
                c=m.row_group(g).column(0)
                for k,r in enumerate(f.read_row_group(g,columns=['title','description','tags','username','freesound_id','license']).to_pylist()):
                    r.update(file=p,group=g,row=k,start=c.dictionary_page_offset or c.data_page_offset,size=c.total_compressed_size,codec=c.compression); r['description']=(r['description'] or '')[:300]; out.append(r)
            return out
        except Exception as e: err=e; time.sleep(2*(t+1))
    print('failed',p,err,flush=True); return []
t=time.time(); n=0
with open(sys.argv[1],'w') as o, cf.ThreadPoolExecutor(40) as ex:
    for k,rows in enumerate(ex.map(one,files)):
        n+=len(rows); o.writelines(json.dumps(r)+'\n' for r in rows)
        if k%100==0: print(k,n,round(time.time()-t),flush=True)
print('done',n,round(time.time()-t))
