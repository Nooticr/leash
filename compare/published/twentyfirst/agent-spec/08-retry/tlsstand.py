# counts the connections that begin on a TLS port with a certificate nobody knows
import socket,ssl,sys,threading,time
c=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(sys.argv[2],sys.argv[3])
s=socket.create_server(('127.0.0.1',int(sys.argv[1]))); t0=time.time()
def one(k):
    try: c.wrap_socket(k,server_side=True).recv(100)
    except Exception as e: print('   +%.2fs %s'%(time.time()-t0,str(e)[:90]),flush=True)
while True:
    k,_=s.accept(); threading.Thread(target=one,args=(k,),daemon=True).start()
