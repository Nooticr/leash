import os
def answer(m,p,h,b):
    if os.path.exists('BUS_DOWN'): return 503,{},'down'
    return 202,{},''
