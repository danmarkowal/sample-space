"""Fits CERTAIN in src/analysis/key.rs. Set PYTHONHASHSEED=0."""
import sys; from gate import *
d=data(); K=['peaky','entropy','outside','hconf','flat','active']; X=np.array([[a[2][k] for k in K] for a in d]); y=np.array([a[4] for a in d]); s=np.array([a[0] for a in d])
can=np.array([a[2]['classes']>=3 and a[2]['entropy']>.45 and np.exp(a[2]['active'])>.7 for a in d]); tr=can&~np.isin(s,['gstest','fstest','hits fstest'])&~np.array([a[0]=='nokey' and hash(a[1])%2==0 for a in d])
w=np.array([1/(s==a).sum()**.6 for a in s]); m=LogisticRegression(alpha=3).fit((X[tr]-X[tr].mean(0))/X[tr].std(0),y[tr],sample_weight=w[tr]/w[tr].mean())
c=m.coef_[0]/X[tr].std(0); b=m.intercept_[0]-(c*X[tr].mean(0)).sum(); print(dict(zip(K,c.round(2))),round(b,2)); p=1/(1+np.exp(-(X@c+b)))*can
for cut in(.45,.5): print(cut); [print(f'  {k:13} shown {(p[s==k]>cut).mean():.0%}, right or relative {y[(s==k)&(p>cut)].mean() if ((s==k)&(p>cut)).any() else 0:.0%}') for k in dict.fromkeys(s)]
q=np.isin(s,['gstest','fstest']); print('calibration on the tests:',[(f'{lo:.1f}+',round(float(y[q&(p>=lo)&(p<lo+.15)].mean()),2),int((q&(p>=lo)&(p<lo+.15)).sum())) for lo in(.3,.45,.6,.75)])
