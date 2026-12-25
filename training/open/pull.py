"""Fetches single sounds out of the big Parquet files by hopping from page to page. pull.py <picks.json> <seconds>"""
import json,sys,os,re,time,struct,collections,threading,concurrent.futures as cf,requests,cramjam,random
R='https://huggingface.co/datasets/benjamin-paine/freesound-laion-640k/resolve/main/'
picks=json.load(open(sys.argv[1])); limit=float(sys.argv[2]); t0=time.time(); local=threading.local(); BIG=15<<20
groups=collections.defaultdict(dict)
for r in picks:
    if not any(os.path.exists(r['out']+e) for e in ('.bin','.skip')): groups[r['file'],r['group'],r['start'],r['size'],r['codec']][r['row']]=r['out']
urls={}; lock=threading.Lock()
def sess():
    if not hasattr(local,'s'): local.s=requests.Session()
    return local.s
turn=collections.defaultdict(threading.Lock)
def url(p):
    with turn[p]:
        u=urls.get(p)
        if u and time.time()-u[1]<1500: return u[0]
        for t in range(30):
            r=sess().get(R+p,headers={'Range':'bytes=0-0'},allow_redirects=False,timeout=30); stats['lookups']+=1
            if r.status_code in (301,302,303,307,308):
                urls[p]=(r.headers['Location'],time.time()); return r.headers['Location']
            time.sleep(float(r.headers.get('Retry-After',10))+1)
        raise RuntimeError(f'resolve {r.status_code}')
def read(p,a,b):
    for t in range(5):
        try:
            r=sess().get(url(p),headers={'Range':f'bytes={a}-{b-1}'},timeout=60)
            if r.status_code==206: return r.content
        except requests.RequestException: pass
        if t: urls.pop(p,None)
        time.sleep(1+2*t)
    raise RuntimeError('read')
def thrift(b):
    """The compact protocol: a struct as {field: value}, and where it ends."""
    i=0
    def var():
        nonlocal i; x=s=0
        while True:
            c=b[i]; i+=1; x|=(c&127)<<s; s+=7
            if c<128: return x
    def val(t):
        nonlocal i
        if t in(1,2): return t==1
        if t==3: i+=1; return b[i-1]
        if t in(4,5,6): x=var(); return (x>>1)^-(x&1)
        if t==7: i+=8; return 0
        if t==8:
            n=var(); i+=n
            if i>len(b): raise IndexError
            return b''
        if t in(9,10):
            h=b[i]; i+=1; n=h>>4; n=var() if n==15 else n; return [val(h&15) for _ in range(n)]
        if t==12: return st()
        raise ValueError(t)
    def st():
        nonlocal i; o={}; f=0
        while True:
            h=b[i]; i+=1
            if h==0: return o
            d=h>>4
            if d: f+=d
            else: x=var(); f=(x>>1)^-(x&1)
            o[f]=val(h&15)
    return st(),i
def plain(b,n):
    out=[];i=0
    for _ in range(n): l=struct.unpack_from('<I',b,i)[0]; out.append(b[i+4:i+4+l]); i+=4+l
    return out
def hybrid(b,width,n):
    out=[];i=0
    while len(out)<n:
        x=s=0
        while True:
            c=b[i];i+=1;x|=(c&127)<<s;s+=7
            if c<128: break
        if x&1:
            k=(x>>1)*width; v=int.from_bytes(b[i:i+k],'little'); i+=k; out+=[(v>>(width*j))&((1<<width)-1) for j in range((x>>1)*8)]
        else:
            k=(width+7)//8; out+=[int.from_bytes(b[i:i+k],'little')]*(x>>1); i+=k
    return out[:n]
stats=collections.Counter()
def work(item):
    (p,g,start,size,codec),want=item; pos=start; end=start+size; row=0; last=max(want); book=None; HEAD=1<<14
    un=(lambda b:b) if codec=='UNCOMPRESSED' else (lambda b: bytes(cramjam.snappy.decompress_raw(b)))
    try:
        if time.time()-t0>limit: return
        parts=[read(p,x,min(end,x+(16<<20))) for x in range(start,end,16<<20)]; whole=b''.join(parts); stats['MB']+=len(whole)//10**6; at=0
        while at<len(whole) and row<=last:
            h,k=thrift(whole[at:at+(1<<16)]); n=h[3]; body=un(whole[at+k:at+k+n]); at+=k+n
            if h[1]==2: book=plain(body,h[7][1]); continue
            data=h[5]; count=data[1]; l=struct.unpack_from('<I',body)[0]; body=body[4+l:]
            vals=[book[x] for x in hybrid(body[1:],body[0],count)] if data[2] in(2,8) else plain(body,count)
            for r in want:
                if row<=r<row+count: open(want[r]+'.bin','wb').write(vals[r-row]); stats['got']+=1
            row+=count
    except Exception as e: stats['failed '+repr(e)[:80]]+=1
for o in {os.path.dirname(r['out']) for r in picks}: os.makedirs(o,exist_ok=True)
items=list(groups.items()); random.Random(1).shuffle(items); print(len(items),'groups',sum(map(len,groups.values())),'sounds',flush=True)
def show():
    while True: time.sleep(15); print(round(time.time()-t0),dict(stats),flush=True)
threading.Thread(target=show,daemon=True).start()
with cf.ThreadPoolExecutor(16) as ex: list(ex.map(work,items))
print('end',round(time.time()-t0),dict(stats))
