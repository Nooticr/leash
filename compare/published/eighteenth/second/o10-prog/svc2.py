def answer(m,p,h,b):
    if h.get('Authorization'): return 200,{'content-type':'application/yaml'},open('pets.yaml').read()
    return 401,{'www-authenticate':'Basic'},'sign in'
