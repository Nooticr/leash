import app, json
E = {
"01-olivia-grant.md": ("olivia.grant@mailbox.example","en","BR-10231","defective","replacement",False,False,"2027-05-14"),
"02-julien-marchal.txt": ("julien.marchal@courrier.example","fr","BR-10244","defective","refund",False,True,"2027-05-15"),
"03-katrin-vogel.pdf": ("k.vogel@postfach.example","de","BR-10257","defective","refund",False,False,"2027-05-16"),
"04-daniel-okafor.md": ("daniel.okafor@inbox.example","en","BR-10302","damaged","refund",True,False,"2027-05-16"),
"05-lucia-herrera.docx": ("lucia.herrera@correo.example","es","BR-10288","return","refund",False,False,"2027-05-15"),
"06-camille-roux.md": ("camille.roux@courrier.example","fr","","return","refund",False,False,"2027-05-17"),
"07-priya-shah.txt": ("priya.shah@mailbox.example","en","BR-10320","double_charge","refund",False,False,"2027-05-17"),
"08-markus-brandt.md": ("markus.brandt@postfach.example","de","BR-10276","double_charge","refund",False,False,"2027-05-17"),
"09-george-whitfield.pdf": ("g.whitfield@inbox.example","en","BR-10297","defective","refund",False,False,"2027-05-17"),
"10-andres-molina.md": ("andres.molina@correo.example","es","BR-10265","defective","replacement",False,False,"2027-05-18"),
"11-sabine-krueger.txt": ("sabine.krueger@postfach.example","de","BR-10333","late_delivery","none",False,False,"2027-05-17"),
"12-tom-becker.md": ("tom.becker@mailbox.example","en","","wrong_item","replacement",False,False,"2027-05-18"),
"13-helene-dubois.md": ("helene.dubois@courrier.example","fr","BR-10318","wrong_item","replacement",False,False,"2027-05-15"),
"14-ravi-menon.docx": ("ravi.menon@inbox.example","en","BR-10249","damaged","refund",False,False,"2027-05-15"),
"15-fiona-clarke.md": ("fiona.clarke@mailbox.example","en","BR-10198","defective","replacement",False,False,"2027-05-16"),
"16-olivia-grant.md": ("olivia.grant@mailbox.example","en","BR-10231","defective","replacement",False,False,"2027-05-17"),
}
K=["from","language","order_id","category","remedy","has_photo","safety","received"]
tk={f:dict(zip(K,v)) for f,v in E.items()}
data=app.load_data()
files=sorted(tk)
d=app.decide_all(files,tk,data)
for f in files: print(f, d[f])
print(app.find_incidents(files,tk,data))
print(app.approvals_list(d))
# check extraction validators accept these
for f in files:
    txt=app.ticket_text("data/tickets/"+f)
    v,r=app.make_extract_check(txt,data["run_date"])(json.dumps({**tk[f],"problem":"x"}))
    assert r is None,(f,r)
print("validators ok")
