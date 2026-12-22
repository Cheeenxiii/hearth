import numpy as np,sys
w=np.fromfile(sys.argv[1],dtype='<i2',offset=44).astype(np.int32)
# per 10 s: share of samples inside silent runs > 200
z=np.abs(w)<8; e=np.flatnonzero(np.diff(np.concatenate([[0],z.view(np.int8),[0]]))); s,t=e[::2],e[1::2]; l=t-s
k=l>200; s=s[k];l=l[k]
v,c=np.unique(l,return_counts=True);o=np.argsort(-c)[:12];print('silence lengths',[(int(v[i]),int(c[i])) for i in o])
d=np.diff(s);h,b=np.histogram(d,bins=np.arange(0,4000,80));print('spacing',{int(b[i]):int(h[i]) for i in np.argsort(-h)[:10]})
print('share per 20s',[round(float(l[(s>=i)&(s<i+960000)].sum()/960000),2) for i in range(0,len(w),960000)])
print('first',s[:10],l[:10])
