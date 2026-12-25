import json,os,sys,importlib.util
s=importlib.util.spec_from_file_location('a2a',os.path.join(os.path.dirname(os.path.abspath(__file__)),'..','o13','a2a.py')); a=importlib.util.module_from_spec(s); s.loader.exec_module(a); a.U='http://127.0.0.1:22521'; a.card['url']=a.U+'/rpc'
def answer(m,p,h,b):
    if p.startswith('/hooks'): return 200,{},''
    if p.startswith('/stock'): return 200,{},'3'
    if p in('/reserve','/audit'): return 200,{'content-type':'text/plain'},'R'
    return a.answer(m,p,h,b)
