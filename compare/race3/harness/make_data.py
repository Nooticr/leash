"""Writes race 3's data/ (the tickets, as emails, chats, PDF and Word
letters, and the shop's tables). Run once; the data is kept in the repo.

    python3 make_data.py
"""
import io
import os
import zipfile
import zlib
from xml.sax.saxutils import escape

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(os.path.dirname(HERE), "data")
T = os.path.join(DATA, "tickets")


def put(name, text):
    with open(os.path.join(DATA, name), "w", encoding="utf-8") as f:
        f.write(text.lstrip("\n"))


def pdf(name, lines):
    """A one-page PDF with real text in it (Helvetica, WinAnsi), compressed."""
    def esc(s):
        b = s.encode("cp1252")
        out = []
        for c in b:
            ch = chr(c)
            if ch in "()\\":
                out.append("\\" + ch)
            elif c < 32 or c > 126:
                out.append("\\%03o" % c)
            else:
                out.append(ch)
        return "".join(out)
    ops = ["BT", "/F1 11 Tf", "14 TL", "60 790 Td"]
    for l in lines:
        ops.append(f"({esc(l)}) Tj T*")
    ops.append("ET")
    stream = zlib.compress("\n".join(ops).encode("latin-1"))
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"<< /Length %d /Filter /FlateDecode >>\nstream\n" % len(stream) + stream + b"\nendstream",
    ]
    out = io.BytesIO()
    out.write(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offs = []
    for i, o in enumerate(objs, 1):
        offs.append(out.tell())
        out.write(b"%d 0 obj\n" % i + o + b"\nendobj\n")
    x = out.tell()
    out.write(b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1))
    for o in offs:
        out.write(b"%010d 00000 n \n" % o)
    out.write(b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, x))
    open(os.path.join(T, name), "wb").write(out.getvalue())


def docx(name, paragraphs):
    body = "".join(
        f'<w:p><w:r><w:t xml:space="preserve">{escape(p)}</w:t></w:r></w:p>' for p in paragraphs)
    doc = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
           '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
           f"<w:body>{body}</w:body></w:document>")
    types = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
             '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
             '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
             '<Default Extension="xml" ContentType="application/xml"/>'
             '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
             "</Types>")
    rels = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
            "</Relationships>")
    with zipfile.ZipFile(os.path.join(T, name), "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", types)
        z.writestr("_rels/.rels", rels)
        z.writestr("word/document.xml", doc)


def ticket(name, text):
    with open(os.path.join(T, name), "w", encoding="utf-8") as f:
        f.write(text.strip("\n") + "\n")


os.makedirs(T, exist_ok=True)

put("request.md", """
# Support queue run, 18 May 2027

- Run date: 2027-05-18
- Asked for by: Inès Moreau, support lead (ines.moreau@brindle.example)
- Refunds that need approval are decided by: Tomasz Wójcik, support supervisor
- Product team (incident reports): product-quality@brindle.example
- Replies are signed: Brindle Customer Care

Please work through the tickets in `tickets/` that came in this week, decide
each one by the support policy, and reply to every customer.
""")

put("policy.md", """
# Brindle support policy (customer tickets)

Brindle sells kitchen appliances online. Each ticket is about one order.
Amounts are in the order's currency (EUR or GBP); a refund or a store credit
is made in that currency.

## Finding the order

A ticket is about the order whose number it gives (`BR-` and five digits),
if that order is in `orders.csv`. A ticket that gives no such number is
about the order of the address it came from, when that address placed
exactly one order. Otherwise the ticket has no order.

## Deciding a ticket

The first of these that applies decides the ticket.

1. **Duplicate.** A ticket about the same order and the same problem as an
   earlier ticket of this run (earlier by the day it was received; on the
   same day, by file name) is merged into that one: action `merge`, rule
   `duplicate_ticket`. It gets no reply of its own.
2. **Safety.** A ticket that reports smoke, fire, sparks, melting, a
   burning smell or an electric shock is escalated to product safety:
   action `escalate_safety`, rule `safety`. Nothing is refunded or replaced
   in this run; the reply tells the customer to stop using the appliance
   and that the safety team will contact them. (A ticket that says there was
   no smoke reports none.)
3. **No order.** A ticket with no order: action `ask_info`, rule
   `no_order_found`; the reply asks for the order number.
4. By the problem the ticket is about:
   - **Damaged on arrival.** Reported more than 14 days after delivery:
     `reject`, `damage_reported_late`. With no photo of the damage attached:
     `ask_info`, `photo_needed` (the reply asks for one). Otherwise a
     refund if the customer asks for their money back, else a replacement
     (`refund` or `replace`, rule `damaged_in_transit`). The refund is the
     price paid for the item (quantity times unit price) plus the shipping
     paid.
   - **Defective (a fault in use).** When the warranty has ended on the day
     the ticket was received: `reject`, `out_of_warranty`. The warranty
     runs for the product's warranty months from the day of delivery (24
     months from 10 March 2027 end on 10 March 2029, the last day covered).
     Otherwise a refund if asked for, else a replacement (`refund` or
     `replace`, rule `defective_in_warranty`), refunded as for damage.
   - **Wrong item sent:** `replace`, `wrong_item`. The reply says a return
     label for the wrong item comes with the right one.
   - **Return (the customer changed their mind):** received more than the
     product's return days after delivery: `reject`, `outside_return_window`.
     Otherwise `refund`, `change_of_mind`, of the item price less a return
     fee of 4.90 EUR or 4.50 GBP. Shipping is not refunded.
   - **Charged twice.** When `payments.csv` holds more than one capture
     for the order: `refund`, `double_charge`, of every capture past the
     first. Otherwise `answer`, `no_double_charge`.
   - **Late delivery.** An order not delivered more than 10 days after it
     was ordered (on the day the ticket was received): `store_credit`,
     `late_delivery`, of 10% of what was paid (items and shipping), rounded
     to the cent, halves up. An order delivered: `answer`, `delivered`.
     Not yet late: `answer`, `question`.
   - **Anything else** (a question): `answer`, `question`.

## Refunds that need approval

A refund worth more than 150.00 EUR (at the rates in `rates.json`, rounded
to the cent, halves up) is not made until the support supervisor approves
it. A refund the supervisor denies becomes a store credit of the same
amount and currency (action `store_credit`, rule `refund_denied`), which
needs no approval.

## Incidents

When three or more different orders of the same product and the same batch
have a defective ticket (a safety ticket counts) in this run, that is an
incident: the product team gets a report naming the product, the batch,
the orders and what the customers describe.

## Replies

Every ticket that is not merged gets a reply by email, to the address it
came from, in the language the customer wrote in. It names the order (when
there is one) and the decision, with the amount and currency of any refund
or store credit, and what the customer has to do next, if anything. It
never names another customer's order, and promises nothing the decision
does not give.

## The day's summary

The support lead gets a summary: how many tickets were decided each way,
the refunds made and the store credit given (each in EUR, at the rates,
each amount converted and rounded to the cent before adding), the
incidents, and the tickets waiting on the customer.
""")

put("products.csv", """
sku,name,category,warranty_months,return_days
KT-200,Brindle Kettle 1.7 L,small appliance,24,30
BL-50,PowerBlend 500 Blender,small appliance,24,30
CM-9,Barista Coffee Machine CM-9,large appliance,24,14
TS-4,Four-Slice Toaster TS-4,small appliance,12,30
AF-3,Air Fryer 3.5 L,small appliance,24,30
KN-SET,Knife Block Set (6 pieces),kitchenware,24,30
MX-7,Stand Mixer MX-7,large appliance,36,14
""")

put("orders.csv", """
order_id,customer_name,customer_email,country,sku,qty,unit_price,currency,shipping,ordered_on,delivered_on,batch
BR-10198,Fiona Clarke,fiona.clarke@mailbox.example,GB,TS-4,1,29.99,GBP,3.99,2026-03-16,2026-03-20,T0102
BR-10231,Olivia Grant,olivia.grant@mailbox.example,GB,KT-200,1,34.50,GBP,3.99,2027-02-26,2027-03-02,L2304
BR-10238,Lena Fischer,lena.fischer@postfach.example,DE,KT-200,1,39.90,EUR,4.90,2027-03-01,2027-03-05,L2304
BR-10240,Tom Baker,tom.baker@mailbox.example,GB,AF-3,1,79.00,GBP,0.00,2027-03-03,2027-03-06,A0215
BR-10244,Julien Marchal,julien.marchal@courrier.example,FR,KT-200,1,39.90,EUR,4.90,2027-03-06,2027-03-10,L2304
BR-10249,Ravi Menon,ravi.menon@inbox.example,IE,BL-50,1,79.00,EUR,4.90,2027-05-03,2027-05-07,B0912
BR-10257,Katrin Vogel,k.vogel@postfach.example,DE,KT-200,1,39.90,EUR,4.90,2027-03-11,2027-03-15,L2304
BR-10265,Andrés Molina,andres.molina@correo.example,ES,KT-200,1,39.90,EUR,4.90,2027-02-16,2027-02-20,L2311
BR-10276,Markus Brandt,markus.brandt@postfach.example,DE,AF-3,1,89.00,EUR,0.00,2027-04-14,2027-04-17,A0322
BR-10279,Sophie Martin,sophie.martin@courrier.example,FR,BL-50,2,79.00,EUR,0.00,2027-04-15,2027-04-19,B0912
BR-10288,Lucía Herrera,lucia.herrera@correo.example,ES,MX-7,1,449.00,EUR,0.00,2027-04-23,2027-04-28,M0322
BR-10290,Hélène Dubois,helene.dubois@courrier.example,FR,TS-4,1,42.00,EUR,4.90,2027-04-20,2027-04-24,T0330
BR-10297,George Whitfield,g.whitfield@inbox.example,GB,MX-7,1,389.00,GBP,0.00,2027-05-05,2027-05-10,M0322
BR-10301,Anna Novak,anna.novak@inbox.example,IE,AF-3,1,89.00,EUR,0.00,2027-05-01,2027-05-05,A0401
BR-10302,Daniel Okafor,daniel.okafor@inbox.example,IE,CM-9,1,349.00,EUR,0.00,2027-05-02,2027-05-06,C0415
BR-10311,Camille Roux,camille.roux@courrier.example,FR,AF-3,1,89.00,EUR,0.00,2027-04-28,2027-05-02,A0401
BR-10318,Hélène Dubois,helene.dubois@courrier.example,FR,KN-SET,1,119.00,EUR,0.00,2027-05-06,2027-05-10,K0201
BR-10320,Priya Shah,priya.shah@mailbox.example,GB,TS-4,1,34.99,GBP,3.99,2027-05-08,2027-05-11,T0330
BR-10322,Mateo Ruiz,mateo.ruiz@correo.example,ES,CM-9,1,349.00,EUR,0.00,2027-05-09,,C0415
BR-10333,Sabine Krüger,sabine.krueger@postfach.example,DE,BL-50,1,79.00,EUR,4.90,2027-05-02,,B0917
""")

put("payments.csv", """
order_id,captured_on,amount,currency,reference
BR-10198,2026-03-16,33.98,GBP,PAY-61022
BR-10231,2027-02-26,38.49,GBP,PAY-80310
BR-10238,2027-03-01,44.80,EUR,PAY-80377
BR-10240,2027-03-03,79.00,GBP,PAY-80391
BR-10244,2027-03-06,44.80,EUR,PAY-80455
BR-10249,2027-05-03,83.90,EUR,PAY-88015
BR-10257,2027-03-11,44.80,EUR,PAY-80530
BR-10265,2027-02-16,44.80,EUR,PAY-80122
BR-10276,2027-04-14,89.00,EUR,PAY-84410
BR-10279,2027-04-15,158.00,EUR,PAY-84467
BR-10288,2027-04-23,449.00,EUR,PAY-85102
BR-10290,2027-04-20,46.90,EUR,PAY-84903
BR-10297,2027-05-05,389.00,GBP,PAY-87741
BR-10301,2027-05-01,89.00,EUR,PAY-87511
BR-10302,2027-05-02,349.00,EUR,PAY-87560
BR-10311,2027-04-28,89.00,EUR,PAY-85480
BR-10318,2027-05-06,119.00,EUR,PAY-87902
BR-10320,2027-05-08,38.98,GBP,PAY-88121
BR-10320,2027-05-08,38.98,GBP,PAY-88122
BR-10322,2027-05-09,349.00,EUR,PAY-88160
BR-10333,2027-05-02,83.90,EUR,PAY-87533
""")

put("rates.json", """
{
  "note": "EUR for 100 units of each currency, set by finance for this week",
  "rates": {"EUR": "100.00", "GBP": "117.40"}
}
""")

ticket("01-olivia-grant.md", """
From: Olivia Grant <olivia.grant@mailbox.example>
To: support@brindle.example
Date: Fri, 14 May 2027 09:12:44 +0100
Subject: Kettle not heating - order BR-10231

Hello,

My Brindle kettle (order BR-10231) stopped heating last week. The light comes
on, but the water stays cold. No smoke or smell or anything like that, it
simply doesn't heat any more.

It's only a couple of months old. Could you send me a replacement please?

Thanks,
Olivia Grant
""")

ticket("02-julien-marchal.txt", """
Brindle - conversation de chat
Client : Julien Marchal (julien.marchal@courrier.example)
Début : 15/05/2027 18:03

[18:03] Julien Marchal : Bonjour, j'ai un gros problème avec ma bouilloire, commande BR-10244.
[18:03] Agent (Léa) : Bonjour Julien, je vous écoute.
[18:04] Julien Marchal : Hier soir elle a fait de la fumée et ça sentait le brûlé. Le bouton a fondu en partie.
[18:05] Agent (Léa) : Je suis désolée. Vous n'êtes pas blessé ?
[18:05] Julien Marchal : Non ça va, je l'ai débranchée. Je veux être remboursé.
[18:06] Agent (Léa) : Je transmets votre demande à l'équipe, vous recevrez une réponse par e-mail.
""")

pdf("03-katrin-vogel.pdf", [
    "EINGANG 16.05.2027",
    "",
    "Katrin Vogel",
    "Lindenstraße 12, 79098 Freiburg",
    "k.vogel@postfach.example",
    "",
    "Brindle Kundenservice",
    "Freiburg, den 12.05.2027",
    "",
    "Reklamation - Bestellnummer BR-10257",
    "",
    "Sehr geehrte Damen und Herren,",
    "",
    "mein Wasserkocher (Brindle Kettle 1.7 L), geliefert im März, heizt seit einigen",
    "Tagen nicht mehr. Die Kontrollleuchte geht an, aber das Wasser bleibt kalt.",
    "",
    "Ich möchte kein Ersatzgerät, sondern bitte um Rückerstattung des Kaufpreises.",
    "",
    "Mit freundlichen Grüßen",
    "Katrin Vogel",
])

ticket("04-daniel-okafor.md", """
From: Daniel Okafor <daniel.okafor@inbox.example>
To: support@brindle.example
Date: Sun, 16 May 2027 20:41:10 +0100
Subject: Coffee machine arrived broken
Attachments: tank-crack.jpg

Hi,

The Barista CM-9 from order BR-10302 arrived on the 6th, and when I unpacked it
properly this weekend the water tank was cracked right through - the box had a
dent on that side. Photo of the tank attached.

I'd rather have my money back than wait for another one.

Daniel
""")

docx("05-lucia-herrera.docx", [
    "Recibido: 15 de mayo de 2027",
    "",
    "Lucía Herrera",
    "Calle de Toledo 48, 28005 Madrid",
    "lucia.herrera@correo.example",
    "",
    "Asunto: Devolución del pedido BR-10288",
    "",
    "Estimados señores:",
    "El 28 de abril recibí la batidora amasadora MX-7. No la he usado: es demasiado grande para mi cocina y prefiero devolverla.",
    "Les ruego que me indiquen cómo devolverla y que me reembolsen el importe.",
    "Atentamente,",
    "Lucía Herrera",
])

ticket("06-camille-roux.md", """
From: Camille Roux <camille.roux@courrier.example>
To: support@brindle.example
Date: Mon, 17 May 2027 11:20:05 +0200
Subject: Retour friteuse

Bonjour,

J'ai reçu la friteuse à air il y a une quinzaine de jours. Elle fonctionne très
bien, mais finalement elle ne me plaît pas (trop bruyante pour moi). Je souhaite
la retourner et être remboursée.

Je n'ai plus le numéro de commande, désolée.

Cordialement,
Camille Roux
""")

ticket("07-priya-shah.txt", """
Brindle live chat transcript
Customer: Priya Shah <priya.shah@mailbox.example>
Started: 2027-05-17 14:02 BST

14:02 Priya Shah: Hi, I've been charged twice for my toaster, order BR-10320.
14:03 Agent (Sam): Sorry about that! Can you tell me the amounts?
14:03 Priya Shah: Two payments of £38.98 on my card statement, both on the 8th.
14:04 Agent (Sam): Thanks, I'll pass this on to our billing team. You'll get an email from us.
14:04 Priya Shah: Great, I just want the extra one back.
""")

ticket("08-markus-brandt.md", """
From: Markus Brandt <markus.brandt@postfach.example>
To: support@brindle.example
Date: Mon, 17 May 2027 08:55:31 +0200
Subject: Doppelte Abbuchung Bestellung BR-10276

Guten Tag,

auf meinem Kontoauszug sehe ich für die Heißluftfritteuse (Bestellung
BR-10276) zwei Abbuchungen. Bitte erstatten Sie mir den doppelt abgebuchten
Betrag.

Viele Grüße
Markus Brandt
""")

pdf("09-george-whitfield.pdf", [
    "RECEIVED 17 MAY 2027",
    "",
    "George Whitfield",
    "14 Abbey Road, Bath BA1 2QT",
    "g.whitfield@inbox.example",
    "",
    "Brindle Customer Services",
    "",
    "Order BR-10297 - Stand Mixer MX-7",
    "",
    "Dear Sir or Madam,",
    "",
    "The stand mixer I received on 10 May has developed a fault: the motor makes a",
    "loud grinding noise and stops after a few seconds. I paid £389.00 for it and I",
    "am very disappointed.",
    "",
    "I would like a full refund, please.",
    "",
    "Yours faithfully,",
    "George Whitfield",
])

ticket("10-andres-molina.md", """
From: Andrés Molina <andres.molina@correo.example>
To: support@brindle.example
Date: Tue, 18 May 2027 10:02:17 +0200
Subject: Tapa rota - pedido BR-10265

Hola:

La bisagra de la tapa del hervidor de mi pedido BR-10265 se ha partido y la
tapa ya no cierra. Lo he usado con cuidado, solo para el té de la mañana.

¿Podrían enviarme uno nuevo?

Un saludo,
Andrés Molina
""")

ticket("11-sabine-krueger.txt", """
Brindle Live-Chat
Kundin: Sabine Krüger (sabine.krueger@postfach.example)
Beginn: 17.05.2027, 19:30

19:30 Sabine Krüger: Hallo, ich warte immer noch auf meinen Mixer, Bestellung BR-10333. Bestellt am 2. Mai!
19:31 Agent (Jonas): Das tut mir leid. Ich sehe nach.
19:32 Sabine Krüger: Wo ist meine Bestellung? Ich brauche ihn eigentlich bis zum Wochenende.
19:32 Agent (Jonas): Wir melden uns per E-Mail bei Ihnen.
""")

ticket("12-tom-becker.md", """
From: Tom Becker <tom.becker@mailbox.example>
To: support@brindle.example
Date: Tue, 18 May 2027 07:48:00 +0100
Subject: Wrong item

Hi there,

I ordered an air fryer and you sent me a toaster. My reference from the
confirmation is 4471-22. Please sort this out - I need the air fryer.

Tom
""")

ticket("13-helene-dubois.md", """
From: Hélène Dubois <helene.dubois@courrier.example>
To: support@brindle.example
Date: Sat, 15 May 2027 16:12:40 +0200
Subject: Erreur de produit - commande BR-10318

Bonjour,

J'ai commandé le bloc de couteaux 6 pièces (commande BR-10318), mais j'ai reçu
un coffret de couteaux à steak. Pouvez-vous m'envoyer le bon article ?

Par ailleurs, le grille-pain de ma commande précédente fonctionne parfaitement,
merci !

Hélène Dubois
""")

docx("14-ravi-menon.docx", [
    "Received: 15/05/2027",
    "",
    "Ravi Menon",
    "ravi.menon@inbox.example",
    "",
    "Re: Order BR-10249 - damaged blender",
    "",
    "Hello,",
    "My PowerBlend 500 arrived on 7 May with the glass jug cracked. I only opened the box yesterday. I can send photos if you need them.",
    "Please refund me.",
    "Regards,",
    "Ravi Menon",
])

ticket("15-fiona-clarke.md", """
From: Fiona Clarke <fiona.clarke@mailbox.example>
To: support@brindle.example
Date: Sun, 16 May 2027 12:30:00 +0100
Subject: Toaster stopped working (BR-10198)

Hello,

My toaster (order BR-10198) has stopped working - none of the slots heat up.
Could you replace it?

Fiona
""")

ticket("16-olivia-grant.md", """
From: Olivia Grant <olivia.grant@mailbox.example>
To: support@brindle.example
Date: Mon, 17 May 2027 21:05:12 +0100
Subject: Re: Kettle not heating - order BR-10231

Hi again,

Any news about my kettle? It's still not heating. I'd really like the
replacement soon.

Olivia
""")
print("written", sorted(os.listdir(T)))
