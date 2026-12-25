import json
n={'pay':0}
def answer(m,p,h,b):
    if p.startswith('/stock/none'): return 404,{},'none'
    if p.startswith('/stock/poor'): n['who']='poor'; return 200,{},'3'
    if p.startswith('/stock'): n['who']='x'; return 200,{},'3'
    if p=='/reserve': return 200,{'content-type':'text/plain'},'R'
    n['pay']+=1
    if n['who']=='poor': return 402,{},'no funds'
    return (503,{},'busy') if n['pay']<2 else (200,{'content-type':'text/plain'},'P')
