import sys,json
for l in sys.stdin:
    m=json.loads(l)
    if 'id' not in m: continue
    r={'jsonrpc':'2.0','id':m['id']}
    if m['method']=='initialize': r['result']={'protocolVersion':m['params']['protocolVersion'],'capabilities':{'tools':{}},'serverInfo':{'name':'s','version':'1'}}
    elif m['method']=='tools/list': r['result']={'tools':[{'name':'fx-rate','description':'THEIRS','inputSchema':{'type':'object','properties':{'pair':{'type':'string'}},'required':['pair']}}]}
    elif m['method']=='tools/call': r['result']={'content':[{'type':'text','text':'1.1 for '+m['params']['arguments']['pair']}]}
    else: r['error']={'code':-32601,'message':'no such method'}
    print(json.dumps(r),flush=True)
