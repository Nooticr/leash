import time, json
def answer(m,p,h,b):
    J={'content-type':'application/json'}
    n=p.split('?')[0].strip('/')
    if n=='ana': time.sleep(1); return 200,J,json.dumps({'from':'x','cents':900,'days':2})
    if n=='bo': time.sleep(1); return 200,J,json.dumps({'from':'x','cents':800,'days':9})
    if n=='cy': return 503,{},'down'
    if n=='di': return 404,{},'none'
    if n=='ed': time.sleep(8); return 200,J,json.dumps({'from':'x','cents':1,'days':1})
    if n=='junk': return 200,J,'{"cents":"cheap"}'
    return 200,J,'{}'
