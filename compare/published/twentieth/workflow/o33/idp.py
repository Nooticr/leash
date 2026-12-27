# stand-in: a sign-in (OAuth2 / OIDC) at /idp and services behind each way of signing in at /api. idp.py PORT
import json,sys,base64,hashlib,time,urllib.parse as U,secrets,jwt,re
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.hazmat.primitives import serialization as S
P=int(sys.argv[1]); B=f"http://127.0.0.1:{P}"; ISS=B+"/idp"
K=rsa.generate_private_key(public_exponent=65537,key_size=2048)
pub=jwt.algorithms.RSAAlgorithm.to_jwk(K.public_key(),as_dict=True); pub.update(kid="k1",use="sig",alg="RS256")
CLIENTPUB=open('client.pub').read()
CODES={}; ISSUED={}; NONCE='n0'; REVOKED=set(); N=[0]
def tok(iss,sub,scope,aud,ttl=3600):
    N[0]+=1; t=jwt.encode({"iss":iss,"sub":sub,"scope":scope,"aud":aud or "x","iat":int(time.time()),"exp":int(time.time())+ttl,"n":N[0]},K,algorithm="RS256",headers={"kid":"k1"}); ISSUED[t]=sub; return t
class H(BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(self,*a): pass
    def js(s,c,o,h={}):
        b=json.dumps(o).encode(); s.send_response(c)
        for k,v in {'content-type':'application/json','content-length':str(len(b)),**h}.items(): s.send_header(k,v)
        s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        u=U.urlparse(s.path); q=dict(U.parse_qsl(u.query)); a=s.headers.get('authorization','')
        if u.path in('/idp/.well-known/openid-configuration','/.well-known/oauth-authorization-server/idp'):
            print('DISCOVERY',u.path,flush=True); return s.js(200,{"issuer":ISS,"token_endpoint":ISS+"/token","authorization_endpoint":ISS+"/authorize","jwks_uri":ISS+"/jwks","revocation_endpoint":ISS+"/revoke","introspection_endpoint":ISS+"/introspect","code_challenge_methods_supported":["S256"],"response_types_supported":["code"]})
        if u.path=='/idp/jwks': return s.js(200,{"keys":[pub]})
        if u.path=='/idp/authorize':
            c=secrets.token_hex(8); CODES[c]=q; print('AUTHORIZE',{k:q[k] for k in q if k in('scope','client_id','response_type','code_challenge_method')},flush=True)
            s.send_response(302); s.send_header('location',q['redirect_uri']+'?'+U.urlencode({"code":c,"state":q['state'],"iss":ISS})); s.send_header('content-length','0'); return s.end_headers()
        if u.path=='/api/basic':
            ok=a=='Basic '+base64.b64encode(b'ana:pw-basic-1').decode(); print('BASIC',ok,flush=True); return s.js(200 if ok else 401,"basic ok" if ok else {"error":"no"})
        if u.path=='/api/digest':
            if not a.startswith('Digest'): print('DIGEST asked',flush=True); return s.js(401,{"error":"no"},{'www-authenticate':f'Digest realm="r", qop="auth", algorithm=SHA-256, nonce="{NONCE}"'})
            d=dict((k,v.strip('"')) for k,v in re.findall(r'(\w+)=("[^"]*"|[^,\s]+)',a)); h=lambda x: hashlib.sha256(x.encode()).hexdigest()
            r=h(f"{h('ana:r:pw-digest-1')}:{NONCE}:{d['nc']}:{d['cnonce']}:auth:{h('GET:'+s.path)}"); ok=r==d['response']; print('DIGEST answered',ok,'password seen:','pw-digest' in a,flush=True)
            return s.js(200 if ok else 401,"digest ok" if ok else {"error":"no"})
        if u.path.startswith('/api/token'):
            t=a.removeprefix('Bearer '); ok=t in ISSUED and t not in REVOKED or t=='bearer-word-1'; print('API',u.path,ok,flush=True)
            if not ok: return s.js(401,{"error":"no"})
            c=jwt.decode(t,options={"verify_signature":False}) if t!='bearer-word-1' else {}
            return s.js(200,f"{c.get('sub','-')} scope={c.get('scope','-')} aud={c.get('aud','-')}")
        s.js(404,{})
    def do_POST(s):
        raw=s.rfile.read(int(s.headers.get('content-length',0))).decode(); ct=s.headers.get('content-type',''); a=s.headers.get('authorization','')
        m=U.parse_qs(raw) if 'form' in ct else {k:v if isinstance(v,list) else [v] for k,v in json.loads(raw or '{}').items()}; f={k:v[0] for k,v in m.items()}
        if s.path=='/idp/revoke': print('REVOKE',f.get('token_type_hint'),flush=True); return s.js(200,{})
        if s.path=='/idp/introspect': print('INTROSPECT',flush=True); return s.js(200,{"active":f.get('token') in ISSUED,"sub":ISSUED.get(f.get('token'))})
        how='none'
        if a.startswith('Basic'): how='client_secret_basic '+str(base64.b64decode(a[6:]).decode()=='desk:sec-ret-1')
        elif 'client_secret' in f: how='client_secret_post '+str(f['client_secret']=='sec-ret-1')
        elif 'client_assertion' in f:
            x=f['client_assertion']; alg=jwt.get_unverified_header(x)['alg']
            if alg=='HS256': jwt.decode(x,'sec-ret-1',algorithms=['HS256'],options={"verify_aud":False}); how='client_secret_jwt True'
            elif x.count('.')==2 and alg=='RS256':
                try: c=jwt.decode(x,CLIENTPUB,algorithms=['RS256'],options={"verify_aud":False}); how='private_key_jwt True sub='+c['sub']+' kid='+str(jwt.get_unverified_header(x).get('kid'))
                except Exception as e: how='assertion given'
        g=f.get('grant_type'); who={'password':'user '+f.get('username','')+('' if f.get('password')=='pw-user-1' else ' WRONG'),'refresh_token':'refreshed '+f.get('refresh_token','')}.get(g,'client '+f.get('client_id','desk'))
        if 'token-exchange' in (g or ''): who=f"exchanged {f.get('subject_token')} by {f.get('actor_token')}"
        if g=='authorization_code':
            q=CODES.pop(f['code']); ok=base64.urlsafe_b64encode(hashlib.sha256(f['code_verifier'].encode()).digest()).rstrip(b'=').decode()==q['code_challenge']; who='person pkce='+str(ok)
        print('TOKEN',ct.split(';')[0],'|',how,'|',{k:v if len(v)>1 else v[0] for k,v in m.items() if k not in('client_assertion','client_secret','code','code_verifier')},flush=True)
        if ' False' in how or 'WRONG' in who: return s.js(401,{"error":"invalid_client"})
        iss='http://evil.example' if 'evil' in f.get('scope','') else ISS
        aud=m.get('audience'); s.js(200,{"access_token":tok(iss,who,f.get('scope',''),aud),"token_type":"Bearer","expires_in":3600,"refresh_token":"r-next","issued_token_type":"urn:ietf:params:oauth:token-type:access_token"})
ThreadingHTTPServer(('127.0.0.1',P),H).serve_forever()
