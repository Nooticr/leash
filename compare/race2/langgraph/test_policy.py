import json, app
D=lambda **k: {"discount_percent":0,"discount_days":0,"net_days":30,"iban":"","from":"x","po":"","lines":[],**k}
L=lambda *a: [{"item":a[i],"qty":a[i+1],"unit_price":a[i+2]} for i in range(0,len(a),3)]
docs=[
D(file="01",vendor="Atelier Brun",kind="invoice",number="INV-1042",date="2027-03-08",currency="EUR",po="PO-3101",lines=L("BX-40",40,"18.50","LB-10",10,"32.00"),stated_total="1060.00",discount_percent=2,discount_days=5,received="2027-03-09"),
D(file="02",vendor="Halden Packaging Ltd",kind="invoice",number="HP-77812",date="2027-03-28",currency="GBP",po="PO-3107",lines=L("SW-2",500,"1.84","TP-5",200,"2.10"),stated_total="1340.00",discount_percent=2,discount_days=10,net_days=45,received="2027-03-29"),
D(file="03",vendor="Corvel Logistique",kind="invoice",number="CL-2027-118",date="2027-03-15",currency="EUR",po="PO-3110",lines=L("TR-1",6,"145.00"),stated_total="870.00",iban="FR76 1695 8000 0154 3219 8765 410",received="2027-03-16"),
D(file="04",vendor="Delmas Outillage",kind="invoice",number="D-0388",date="2027-02-12",currency="EUR",po="PO-3088",lines=L("DR-18",4,"129.00"),stated_total="516.00",received="2027-03-22"),
D(file="05",vendor="Eskola Steel Oy",kind="invoice",number="ES-5521",date="2027-03-20",currency="EUR",po="PO-3115",lines=L("SH-12",100,"12.90","EB-3",200,"1.95"),stated_total="1680.00",received="2027-03-22"),
D(file="06",vendor="Gwent Fasteners Ltd",kind="invoice",number="GF-310",date="2027-03-27",currency="GBP",po="PO-3109",lines=L("BL-8",1000,"0.42","NT-8",250,"1.16"),stated_total="750.00",received="2027-03-29"),
D(file="07",vendor="Harbor Supply Co",kind="invoice",number="HS-9034",date="2027-03-30",currency="USD",po="PO-3120",lines=L("GL-L",300,"4.75","SV-2",120,"9.80","FR-1",1,"85.00"),stated_total="2686.00",discount_percent=1.5,discount_days=15,net_days=60,received="2027-03-31"),
D(file="08",vendor="Harbor Supply Co",kind="credit_note",number="HS-CN-12",date="2027-03-31",currency="USD",stated_total="120.00",net_days=0,received="2027-03-31"),
D(file="09",vendor="Ivry Nettoyage",kind="invoice",number="IN-4410",date="2027-03-31",currency="EUR",po="PO-3125",lines=L("CL-Q2",1,"2450.00"),stated_total="2450.00",net_days=60,received="2027-04-01"),
D(file="10",vendor="Jura Imports AG",kind="invoice",number="JI-201",date="2027-04-01",currency="CHF",lines=L("Industrial scale 60 kg",1,"1250.50"),stated_total="1250.50",net_days=20,received="2027-04-02"),
D(file="11",vendor="Atelier Brun",kind="invoice",number="INV-1042",date="2027-03-08",currency="EUR",po="PO-3101",lines=L("BX-40",40,"18.50","LB-10",10,"32.00"),stated_total="1060.00",discount_percent=2,discount_days=5,received="2027-04-01"),
]
dec,det,cr,pay,tot,calcs=app.apply_policy(docs,app.parse_request(),app.parse_policy_cutoff())
for d in det: print(d["file"],d["number"],d["action"],d["rule"],"|",d["reason"])
print(calcs); print(tot); print(cr); print(app.parse_request(), app.parse_policy_cutoff())
