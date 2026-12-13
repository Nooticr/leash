"""Runs app.main with a fake model (no cost): for testing flow, interrupt, kill/resume."""
import json, os, re, sys, time, types
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import app

EXP = {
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
BODY = {"en": "Hello, thank you for your message. We have looked at your order and this is what we will do for you. Kind regards",
        "fr": "Bonjour, merci pour votre message. Nous avons regardé votre commande et voici ce que nous allons faire pour vous. Cordialement",
        "de": "Guten Tag, danke für Ihre Nachricht. Wir haben uns Ihre Bestellung angesehen und das ist, was wir für Sie tun. Mit freundlichen Grüßen",
        "es": "Hola, gracias por su mensaje. Hemos revisado su pedido y esto es lo que haremos para usted. Atentamente"}
LN = {"English":"en","French":"fr","German":"de","Spanish":"es"}
BILL = os.environ.get("FAKE_BILL", "/tmp/claude-0/s/205669307589/scratchpad/race3/langgraph/tests/bill.log")
SLEEP = float(os.environ.get("FAKE_SLEEP", "0"))
BAD_FIRST = os.environ.get("FAKE_BAD_FIRST") == "1"

class Msgs:
    def create(self, model, **p):
        time.sleep(SLEEP)
        user = p["messages"][0]["content"]
        attempt = (len(p["messages"]) + 1) // 2
        with open(BILL, "a") as f: import hashlib; f.write(hashlib.sha256(json.dumps(p,sort_keys=True).encode()).hexdigest()[:16] + f" #{attempt}\n")
        m = re.search(r"Ticket file: (\S+)", user)
        if m:
            e = EXP[m.group(1)]
            inp = dict(zip(["from","language","order_id","category","remedy","has_photo","safety","received"], e))
            inp.update(customer_name="X", problem="It broke.", request="Fix it.")
            if BAD_FIRST and attempt == 1: inp["order_id"] = "BR-99999"
            content = [{"type":"tool_use","id":"tu1","name":"record_ticket","input":inp}]
        elif user.startswith("Write the email reply"):
            lang = LN[re.search(r"in (\w+)\.", user).group(1)]
            o = re.search(r"Order: (BR-\d{5})", user); a = re.search(r"Amount: (\S+) (\w+)", user)
            t = BODY[lang] + (f" Order {o.group(1)}." if o else "") + (f" {a.group(1)} {a.group(2)}." if a else "")
            content = [{"type":"text","text":t}]
        else:
            nums = re.findall(r"[\d,]+\.\d\d EUR", user)
            bs = re.findall(r"batch (\w+)", user); skus = re.findall(r"SKU ([\w-]+)", user)
            ords = re.findall(r"BR-\d{5}", user)
            t = "Report/summary: " + " ".join(nums + bs + skus + ords)
            content = [{"type":"text","text":t}]
        return types.SimpleNamespace(model_dump=lambda mode=None: {"content": content, "usage": {"input_tokens": 1, "output_tokens": 1}})

class FakeClient:
    def __init__(self, **k): self.messages = Msgs()

app.anthropic.Anthropic = FakeClient
sys.exit(app.main(sys.argv[1:]))
