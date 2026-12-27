import json, os
D=os.path.dirname(__file__)
J={'content-type':'application/json'}
pet={'id':7,'name':'Rex','kind':'dog','tag':None,'owner':{'name':'Ana'}}
def answer(m,p,h,b):
    q=p.split('?')[0]
    if q=='/openapi.yaml': return 200,{'content-type':'application/yaml'},open(D+'/pets.yaml').read()
    if h.get('Authorization')!='Bearer tok1': return 401,J,'{"error":"no key"}'
    if q=='/api/pet/7' and m=='GET': return 200,J,json.dumps(pet)
    if q=='/api/pet/7' and m=='DELETE': return 204,{},''
    if q=='/api/pet/search': return 200,J,json.dumps([pet])
    if q=='/api/pet' and m=='POST':
        d=json.loads(b)
        if d.get('name')=='bad': return 422,J,'{"error":{"code":"name_taken","message":"taken"}}'
        return 201,dict(J,**{'x-rate':'9'}),json.dumps(dict(d,id=8))
    if q=='/api/photo/7': return 200,{'content-type':'image/png'},b'\x89PNG\r\n\x1a\n'+b'0'*20
    if q=='/api/old/7': return 302,{'location':'/api/pet/7'},''
    return 404,J,'{"error":"no such"}'
