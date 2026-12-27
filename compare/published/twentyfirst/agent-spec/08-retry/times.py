import json,sys
p=None
for l in open(sys.argv[1]):
    r=json.loads(l); print('  ',r['method'],r['path'],'+%.2fs'%(r['t']-(p if p is not None else r['t']))); p=r['t']
