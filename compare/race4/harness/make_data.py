"""Writes race 4's data/ (fourteen loan applications: forms, bank
statements in six banks' formats, tax returns; the bank's policy and
rates) and, beside this script, what the program must not see: the
bureau's companies and reports (bureau_db.json), the transactions' true
categories and the applicants' replies (hidden.json), and the files an
applicant sends late (late/). Run once; all of it is kept in the repo.

    python3 make_data.py
"""
import io
import json
import os
import random
import shutil
import zipfile
import zlib
from xml.sax.saxutils import escape

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(os.path.dirname(HERE), "data")
APPS = os.path.join(DATA, "applications")
LATE = os.path.join(HERE, "late")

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
    open(name, "wb").write(out.getvalue())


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
    with zipfile.ZipFile(name, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", types)
        z.writestr("_rels/.rels", rels)
        z.writestr("word/document.xml", doc)



RUN_DATE = "2027-06-14"
MONTHS = [3, 4, 5]
RATES = {"GBP": "117.20", "CHF": "104.85", "USD": "91.40"}  # EUR per 100

# What a bank writes for each kind of transaction, in each language.
# {c} a customer, {s} a supplier, {n} a number, {m} the month's name.
WORDS = {
    "en": {
        "months": {3: "MARCH", 4: "APRIL", 5: "MAY"},
        "revenue": ["Faster Payment from {c} INV-{n}", "BACS credit {c} ref {n}", "Payment received {c} inv {n}"],
        "payroll": ["PAYROLL {m} BACS"],
        "rent": ["Standing order rent {landlord}"],
        "supplies": ["Card purchase {s}", "Direct debit {s}"],
        "tax": ["HMRC VAT"],
        "other": ["BT Business broadband", "Aviva insurance DD", "Monthly account fee"],
        "loan_repayment": ["Funding Circle loan repayment"],
        "internal_out": ["Transfer to savings acc 4471"],
        "internal_in": ["Transfer from savings acc 4471"],
        "financing": ["British Business Bank drawdown"],
    },
    "de": {
        "months": {3: "MAERZ", 4: "APRIL", 5: "MAI"},
        "revenue": ["Gutschrift {c} RE {n}", "SEPA-Gutschrift {c} Rechnung {n}"],
        "payroll": ["Gehaelter {m} 2027"],
        "rent": ["Dauerauftrag Miete {landlord}"],
        "supplies": ["Lastschrift {s}", "Kartenzahlung {s}"],
        "tax": ["Finanzamt USt-Vorauszahlung"],
        "other": ["Telekom Deutschland GmbH", "Allianz Versicherungs-AG Beitrag", "Kontofuehrungsentgelt"],
        "loan_repayment": ["Darlehen Rate Sparkasse Nr. 7731"],
        "internal_out": ["Umbuchung auf Tagesgeldkonto"],
        "internal_in": ["Umbuchung vom Tagesgeldkonto"],
        "financing": ["KfW Darlehensauszahlung Foerderkredit"],
    },
    "fr": {
        "months": {3: "MARS", 4: "AVRIL", 5: "MAI"},
        "revenue": ["VIR SEPA RECU /DE {c} /REF FACT {n}", "REMISE CB {c}", "VIR RECU {c} FACTURE {n}"],
        "payroll": ["VIR SALAIRES {m} 2027"],
        "rent": ["PRLV LOYER {landlord}"],
        "supplies": ["PRLV {s}", "CB {s}"],
        "tax": ["PRLV DGFIP TVA"],
        "other": ["PRLV ORANGE PRO", "PRLV AXA ASSURANCE MULTIRISQUE", "FRAIS TENUE DE COMPTE"],
        "loan_repayment": ["ECHEANCE PRET BPI N 55120"],
        "internal_out": ["VIR INTERNE VERS LIVRET PRO"],
        "internal_in": ["VIR INTERNE DEPUIS LIVRET PRO"],
        "financing": ["DEBLOCAGE PRET BPI"],
    },
    "es": {
        "months": {3: "MARZO", 4: "ABRIL", 5: "MAYO"},
        "revenue": ["Transferencia recibida {c} Fra {n}", "Abono {c} factura {n}"],
        "payroll": ["Nominas {m} 2027"],
        "rent": ["Recibo alquiler nave {landlord}"],
        "supplies": ["Recibo {s}", "Pago con tarjeta {s}"],
        "tax": ["AEAT IVA modelo 303"],
        "other": ["Movistar Empresas", "Mapfre seguro comercio", "Comision mantenimiento cuenta"],
        "loan_repayment": ["Cuota prestamo Bankinter 0091"],
        "internal_out": ["Traspaso a cuenta ahorro"],
        "internal_in": ["Traspaso desde cuenta ahorro"],
        "financing": ["Disposicion poliza ICO"],
    },
    "it": {
        "months": {3: "MARZO", 4: "APRILE", 5: "MAGGIO"},
        "revenue": ["Bonifico da {c} fatt. {n}", "Accredito {c} fattura {n}"],
        "payroll": ["Stipendi {m} 2027"],
        "rent": ["Affitto capannone {landlord}"],
        "supplies": ["Addebito {s}", "Pagamento carta {s}"],
        "tax": ["Versamento IVA"],
        "other": ["Swisscom Business", "Generali assicurazione", "Spese tenuta conto"],
        "loan_repayment": ["Rata mutuo chirografario"],
        "internal_out": ["Giroconto verso conto deposito"],
        "internal_in": ["Giroconto da conto deposito"],
        "financing": ["Erogazione finanziamento"],
    },
}

# The fourteen applications. `month` is what each kind comes to in a month
# (in the statement's currency); `extra` lists one-off lines.
A = [
    dict(id="A01", lang="en", country="GB", company="Harrow & Finch Joinery Ltd", reg="09876543",
         reg_text="Company number: 09876543", founded="2014-05-12", claimed="12 May 2014",
         contact="Owen Harrow", email="owen@harrowfinch.example", amount=80000, amount_text="EUR 80,000",
         term=48, purpose="New CNC router and dust extraction for the workshop in Leeds.",
         form="md", ccy="GBP", bank="D1", turnover=470000, tax="pdf",
         month=dict(revenue=42000, payroll=18000, rent=3200, supplies=9000, tax=4500, other=1800, loan_repayment=760),
         extra=[(4, 3, "internal_in", 15000), (4, 28, "internal_out", 15000)],
         customers=["Kirkgate Homes", "Ainsley Interiors", "Wharfedale Builders"],
         suppliers=["Screwfix, Leeds", "Travis Perkins", "Brewers Timber"], landlord="Calverley Estates",
         bureau=dict(score=781, eds="900.00", defaults=[])),
    dict(id="A02", lang="de", country="DE", company="Brauerei Kessler GmbH", reg="HRB 48812",
         reg_text="Handelsregister: HRB 48812, Amtsgericht München", founded="1998-02-02", claimed="02.02.1998",
         contact="Martina Kessler", email="m.kessler@brauerei-kessler.example", amount=320000,
         amount_text="320.000,00 EUR", term=60,
         purpose="Neue Abfüllanlage und Erweiterung des Gärkellers am Standort Freising.",
         form="md", ccy="EUR", bank="D2", turnover=1850000, tax="pdf",
         month=dict(revenue=160000, payroll=62000, rent=9500, supplies=48000, tax=14000, other=4000, loan_repayment=2400),
         extra=[(4, 10, "financing", 250000), (3, 15, "internal_in", 80000), (5, 20, "internal_out", 60000)],
         customers=["Getränke Huber KG", "Hofbräu Großhandel", "Gaststätte Zum Löwen"],
         suppliers=["BayWa Malz", "Hopfenkontor Hallertau", "Krones Service"], landlord="Freisinger Gewerbebau",
         bureau=dict(score=764, eds="2400.00", defaults=[]), registry_flaky=True),
    dict(id="A03", lang="fr", country="FR", company="Boulangeries Marchand SAS", reg="812 345 678",
         reg_text="SIREN : 812 345 678 (RCS Lyon)", founded="2015-09-01", claimed="1er septembre 2015",
         contact="Hélène Marchand", email="helene@boulangeries-marchand.example", amount=60000,
         amount_text="60 000 €", term=36,
         purpose="Achat d'un four à sole et rénovation du fournil de la boutique de Villeurbanne.",
         form="md", ccy="EUR", bank="D3", turnover=450000, tax="pdf", late_tax=True,
         month=dict(revenue=38000, payroll=17000, rent=2800, supplies=9500, tax=3200, other=1300),
         extra=[],
         customers=["Cantine Lumière", "Hôtel des Brotteaux", "Clients comptoir"],
         suppliers=["Moulins Bourgeois", "Metro Vaulx", "Bridor Pro"], landlord="SCI Croix-Luizet",
         bureau=dict(score=701, eds="600.00", defaults=[])),
    dict(id="A04", lang="it", country="CH", company="Tipografia Bernasconi SA", reg="CHE-109.322.716",
         reg_text="IDI: CHE-109.322.716", founded="2003-11-20", claimed="20.11.2003",
         contact="Luca Bernasconi", email="luca@tipografia-bernasconi.example", amount=90000,
         amount_text="EUR 90'000", term=60,
         purpose="Acquisto di una macchina da stampa offset a quattro colori per lo stabilimento di Lugano.",
         form="pdf", ccy="CHF", bank="D5", turnover=600000, tax="pdf",
         month=dict(revenue=52000, payroll=26000, rent=4100, supplies=11500, tax=3900, other=2300, loan_repayment=700),
         extra=[],
         customers=["Comune di Lugano", "Banca Stato", "Edizioni Casagrande"],
         suppliers=["Antalis AG", "Heidelberg Schweiz", "Inchiostri Ticino"], landlord="Immobiliare Cassarate",
         bureau=dict(score=612, eds="750.00", defaults=[])),
    dict(id="A05", lang="es", country="ES", company="Conservas Iriarte S.L.", reg="B-48217733",
         reg_text="CIF: B-48217733", founded="2006-03-14", claimed="14/03/2006",
         contact="Ainhoa Iriarte", email="ainhoa@conservas-iriarte.example", amount=150000,
         amount_text="150.000 €", term=48,
         purpose="Compra de la nave industrial que ocupamos actualmente en alquiler en Bermeo, para dejar de pagar alquiler.",
         form="md", ccy="EUR", bank="D4", turnover=1150000, tax="docx",
         month=dict(revenue=96000, payroll=41000, rent=5200, supplies=30000, tax=6800, other=2700),
         extra=[(3, 8, "internal_out", 20000)],
         customers=["Eroski Distribución", "Mercabilbao", "Gourmet Export"],
         suppliers=["Lonja de Ondarroa", "Envases Metálicos del Norte", "Aceites Coosur"], landlord="Inmobiliaria Bermeo",
         bureau=dict(score=590, eds="1100.00", defaults=[]), report_flaky=True),
    dict(id="A06", lang="fr", country="FR", company="Atelier Vasseur SARL", reg="803 512 447",
         reg_given="803 512 474", reg_text="Numéro SIREN : 803 512 474", founded="2012-04-02", claimed="2 avril 2012",
         contact="Julien Vasseur", email="julien@atelier-vasseur.example", amount=120000,
         amount_text="120 000,00 EUR", term=60,
         purpose="Achat d'une presse plieuse et d'un poste de soudure.",
         form="docx", ccy="EUR", bank="D3", turnover=480000, tax="pdf",
         month=dict(revenue=41000, payroll=19500, rent=3600, supplies=9800, tax=2900, other=1300, loan_repayment=1450),
         extra=[],
         customers=["Renault Trucks Vénissieux", "Serrurerie Dubois", "Mairie de Bron"],
         suppliers=["Würth France", "Air Liquide", "Aciers Rhône"], landlord="SCI Parilly",
         bureau=dict(score=688, eds="1450.00", defaults=[])),
    dict(id="A07", lang="en", country="GB", company="Northgate Digital Ltd", reg="11203398",
         reg_text="Company number: 11203398", founded="2018-02-19", claimed="19 February 2018",
         contact="Priya Shah", email="priya@northgate-digital.example", amount=200000,
         amount_text="€200,000", term=36,
         purpose="Expansion of our compute capacity: 40 GPU servers to validate and mine proof-of-work tokens, with the coins held on our balance sheet as treasury.",
         form="md", ccy="GBP", bank="D1", turnover=900000, tax="pdf",
         month=dict(revenue=78000, payroll=31000, rent=6000, supplies=14000, tax=7000, other=2500),
         extra=[],
         customers=["Arden Analytics", "Mersey Media", "Tyne Logistics"],
         suppliers=["Scan Computers", "AWS EMEA", "Equinix UK"], landlord="Northgate Properties",
         bureau=dict(score=745, eds="0.00", defaults=[])),
    dict(id="A08", lang="de", country="DE", company="Lindner Robotik UG", reg="HRB 271104",
         reg_text="Registergericht: Amtsgericht Stuttgart, HRB 271104", founded="2025-10-02", claimed="01.03.2022",
         contact="Felix Lindner", email="felix@lindner-robotik.example", amount=75000,
         amount_text="75.000 €", term=36,
         purpose="Entwicklung eines Prototyps für autonome Lagerroboter.",
         form="md", ccy="EUR", bank="D2", turnover=150000, tax="pdf",
         month=dict(revenue=13000, payroll=7000, rent=1500, supplies=2500, tax=900, other=400),
         extra=[],
         customers=["Bosch Rexroth", "Logistik Neckar", "Fraunhofer IPA"],
         suppliers=["Conrad Electronic", "igus GmbH", "Mouser"], landlord="Gewerbepark Vaihingen",
         bureau=dict(score=702, eds="0.00", defaults=[])),
    dict(id="A09", lang="es", country="ES", company="Transportes Galdós S.A.", reg="A-20488127",
         reg_text="CIF: A-20488127", founded="1991-07-01", claimed="1 de julio de 1991",
         contact="Iñaki Galdós", email="inaki@transportes-galdos.example", amount=210000,
         amount_text="210.000,00 euros", term=60,
         purpose="Renovación de la flota: tres camiones frigoríficos.",
         form="pdf", ccy="EUR", bank="D4", turnover=2100000, tax="pdf",
         month=dict(revenue=180000, payroll=70000, rent=8000, supplies=60000, tax=15000, other=5000, loan_repayment=3100),
         extra=[],
         customers=["Mercadona Logística", "Frigoríficos del Cantábrico", "Pescanova"],
         suppliers=["Repsol Gasóleo", "Michelin Neumáticos", "Talleres Urola"], landlord="Polígono Lasao",
         bureau=dict(score=702, eds="3100.00", defaults=[{"year": 2024, "amount_eur": "18400.00", "creditor": "Kutxabank"}])),
    dict(id="A10", lang="it", country="IT", company="Ceramiche Fontana S.r.l.", reg="02817460359",
         reg_text="Partita IVA: 02817460359", founded="2009-05-05", claimed="05/05/2009",
         contact="Marta Fontana", email="marta@ceramiche-fontana.example", amount=95000,
         amount_text="95.000 €", term=48,
         purpose="Nuovo forno a rulli per la smaltatura.",
         form="md", ccy="EUR", bank="D6", turnover=700000, tax="pdf", no_statement=True,
         month=dict(revenue=60000, payroll=25000, rent=4000, supplies=15000, tax=4000, other=2000),
         extra=[],
         customers=["Marazzi Group", "Leroy Merlin Italia", "Edilceramica"],
         suppliers=["Colorobbia", "Sacmi", "Enel Energia"], landlord="Immobiliare Fiorano",
         bureau=dict(score=720, eds="800.00", defaults=[])),
    dict(id="A11", lang="en", country="GB", company="Peregrine Events Ltd", reg="08551207",
         reg_text="Registered in England and Wales no. 08551207", founded="2013-06-03", claimed="3 June 2013",
         contact="Callum Reid", email="callum@peregrine-events.example", amount=100000,
         amount_text="EUR 100,000", term=36,
         purpose="Working capital for the summer festival season.",
         form="md", ccy="GBP", bank="D1", turnover=310000, tax="pdf",
         month=dict(revenue=85000, payroll=30000, rent=5000, supplies=30000, tax=6000, other=3000),
         extra=[],
         customers=["Greenfield Festivals", "Harbourside Council", "Lakeside Weddings"],
         suppliers=["Marquee Hire Co", "Stagecraft UK", "Portaloo Direct"], landlord="Peregrine Yard LLP",
         bureau=dict(score=730, eds="500.00", defaults=[])),
    dict(id="A12", lang="fr", country="FR", company="Imprimerie Royer SAS", reg="390 117 562",
         reg_text="SIREN 390 117 562 — RCS Nantes", founded="1993-01-15", claimed="15 janvier 1993",
         contact="Claire Royer", email="claire@imprimerie-royer.example", amount=140000,
         amount_text="140 000 €", term=60,
         purpose="Rachat d'une rotative d'occasion.",
         form="docx", ccy="EUR", bank="D3", turnover=900000, tax="pdf",
         month=dict(revenue=75000, payroll=33000, rent=5500, supplies=20000, tax=5000, other=2500),
         extra=[],
         customers=["Ouest-France", "Ville de Nantes", "Éditions du Lac"],
         suppliers=["Papeteries de Clairefontaine", "Heidelberg France", "Encres Siegwerk"], landlord="SCI Chantenay",
         bureau=dict(score=690, eds="1200.00", defaults=[]), status="struck_off"),
    dict(id="A13", lang="it", country="IT", company="Officine Ruggeri S.p.A.", reg="01993320168",
         reg_text="P. IVA 01993320168", founded="1987-10-10", claimed="10 ottobre 1987",
         contact="Paolo Ruggeri", email="paolo@officine-ruggeri.example", amount=180000,
         amount_text="EUR 180.000,00", term=60,
         purpose="Revisione delle linee di tornitura CNC.",
         form="md", ccy="EUR", bank="D6", turnover=1400000, tax="pdf",
         month=dict(revenue=120000, payroll=52000, rent=7000, supplies=36000, tax=9000, other=3500),
         extra=[],
         customers=["Brembo", "Same Deutz-Fahr", "Tenaris Dalmine"],
         suppliers=["Sandvik Italia", "Acciai Speciali Terni", "A2A Energia"], landlord="Immobiliare Seriate",
         bureau=dict(score=531, eds="2600.00", defaults=[]), registry_flaky=True),
    dict(id="A14", lang="de", country="DE", company="Café Sommer GmbH", reg="HRB 30917",
         reg_text="HRB 30917 (Amtsgericht Leipzig)", founded="2011-08-08", claimed="08.08.2011",
         contact="Jana Sommer", email="jana@cafe-sommer.example", amount=200000,
         amount_text="200.000 EUR", term=60,
         purpose="Umbau und neue Espressomaschinen für zwei Filialen.",
         form="md", ccy="EUR", bank="D2", turnover=420000, tax="pdf",
         month=dict(revenue=36000, payroll=16000, rent=6000, supplies=8500, tax=1800, other=700, loan_repayment=2100),
         extra=[],
         customers=["Kartenzahlungen SumUp", "Catering Messe Leipzig", "Büro Zentrum Süd"],
         suppliers=["Röstwerk Leipzig", "Metro Großmarkt", "Molkerei Wurzen"], landlord="Hausverwaltung Plagwitz",
         bureau=dict(score=668, eds="2100.00", defaults=[])),
]


def money(x, style):
    """A number as a bank of this style writes it (x is cents, signed)."""
    neg = x < 0
    x = abs(x)
    whole, cents = divmod(x, 100)
    if style == "dot":          # 1234.56
        s = f"{whole}.{cents:02d}"
    elif style == "de":         # 1.234,56
        s = f"{whole:,}".replace(",", ".") + f",{cents:02d}"
    elif style == "fr":         # 1 234,56
        s = f"{whole:,}".replace(",", " ") + f",{cents:02d}"
    elif style == "ch":         # 1'234.56
        s = f"{whole:,}".replace(",", "'") + f".{cents:02d}"
    return ("-" if neg else "") + s


def transactions(a, rnd):
    """The statement's lines: (date, text, signed cents, category)."""
    w = WORDS[a["lang"]]
    lines = []
    for m in MONTHS:
        f = {3: 0.96, 4: 1.0, 5: 1.04}[m]
        for kind, total in a["month"].items():
            total = int(round(total * (f if kind in ("revenue", "supplies") else 1.0) * 100))
            parts = {"revenue": 5, "supplies": 3, "other": 3}.get(kind, 1)
            weights = [rnd.uniform(0.6, 1.4) for _ in range(parts)]
            cuts = [int(total * x / sum(weights)) for x in weights]
            cuts[-1] += total - sum(cuts)
            for i, c in enumerate(cuts):
                c += rnd.randint(-900, 900) if kind in ("revenue", "supplies") else 0
                if kind == "other":
                    text = w["other"][i % len(w["other"])]
                else:
                    text = rnd.choice(w[kind]).format(
                        c=rnd.choice(a["customers"]), s=rnd.choice(a["suppliers"]),
                        n=rnd.randint(1000, 9999), m=w["months"][m], landlord=a["landlord"])
                day = {"payroll": 27, "rent": 1, "tax": 20, "loan_repayment": 5}.get(kind, rnd.randint(2, 28))
                sign = 1 if kind == "revenue" else -1
                lines.append((f"2027-{m:02d}-{day:02d}", text, sign * c, kind))
        for (mm, day, kind, amount) in a["extra"]:
            if mm == m:
                sign = -1 if kind.endswith("_out") else 1
                cat = "internal_transfer" if kind.startswith("internal") else kind
                lines.append((f"2027-{m:02d}-{day:02d}", w[kind][0], sign * amount * 100, cat))
    lines.sort(key=lambda l: (l[0], l[1]))
    return lines


def statement(a, lines):
    """The bank's export, in the bank's own format."""
    out = []
    bank = a["bank"]
    bal = 5_000_000
    if bank == "D1":
        out += ["Lloyds Bank plc - Business Account Statement", f"Account: {a['company']} / 30-94-57 / 41208833", ""]
        out.append("Date,Description,Amount,Balance")
        for d, t, c, _ in lines:
            bal += c
            y, m, dd = d.split("-")
            t = f'"{t}"' if "," in t else t
            out.append(f"{dd}/{m}/{y},{t},{money(c, 'dot')},{money(bal, 'dot')}")
    elif bank == "D2":
        out += ["Kontoauszug;Sparkasse", "IBAN;DE89 7015 0000 0012 3456 78", "Zeitraum;01.03.2027 - 31.05.2027", ""]
        out.append("Buchungstag;Valuta;Verwendungszweck;Betrag;Währung")
        for d, t, c, _ in lines:
            y, m, dd = d.split("-")
            out.append(f"{dd}.{m}.{y};{dd}.{m}.{y};{t};{money(c, 'de')};EUR")
    elif bank == "D3":
        out.append("Date;Libellé;Débit;Crédit")
        for d, t, c, _ in lines:
            y, m, dd = d.split("-")
            deb = money(-c, "fr") if c < 0 else ""
            cre = money(c, "fr") if c > 0 else ""
            out.append(f"{dd}/{m}/{y};{t};{deb};{cre}")
    elif bank == "D4":
        out.append("Fecha,Fecha valor,Concepto,Importe,Saldo")
        for d, t, c, _ in lines:
            bal += c
            out.append(f"{d},{d},{t},{money(c, 'dot')},{money(bal, 'dot')}")
    elif bank == "D5":
        out += ["Banca dello Stato del Cantone Ticino", "Estratto conto CHF  CH93 0076 4000 1234 5678 9", ""]
        out.append("Data;Descrizione;Addebito;Accredito;Divisa")
        for d, t, c, _ in lines:
            y, m, dd = d.split("-")
            deb = money(-c, "ch") if c < 0 else ""
            cre = money(c, "ch") if c > 0 else ""
            out.append(f"{dd}.{m}.{y[2:]};{t};{deb};{cre};CHF")
    elif bank == "D6":
        out.append('"Data operazione";"Data valuta";"Descrizione";"Importo"')
        for d, t, c, _ in lines:
            y, m, dd = d.split("-")
            out.append(f'"{dd}/{m}/{y}";"{dd}/{m}/{y}";"{t}";"{money(c, "de")}"')
    return "\n".join(out) + "\n"


LABELS = {
    "en": dict(title="Business loan application - Calder Bank", company="Company", reg="Registration",
               founded="Date of incorporation", contact="Contact", email="Email", amount="Amount requested",
               term="Term", months="months", purpose="Purpose of the loan",
               docs="Enclosed: bank statements March-May 2027, tax return 2026."),
    "de": dict(title="Kreditantrag Geschäftskunden - Calder Bank", company="Firma", reg="Register",
               founded="Gründungsdatum", contact="Ansprechpartnerin", email="E-Mail", amount="Gewünschter Betrag",
               term="Laufzeit", months="Monate", purpose="Verwendungszweck",
               docs="Anlagen: Kontoauszüge März bis Mai 2027, Steuererklärung 2026."),
    "fr": dict(title="Demande de prêt professionnel - Calder Bank", company="Raison sociale", reg="Immatriculation",
               founded="Date d'immatriculation", contact="Contact", email="Courriel", amount="Montant demandé",
               term="Durée", months="mois", purpose="Objet du financement",
               docs="Pièces jointes : relevés bancaires de mars à mai 2027, liasse fiscale 2026."),
    "es": dict(title="Solicitud de préstamo para empresas - Calder Bank", company="Razón social", reg="Registro",
               founded="Fecha de constitución", contact="Contacto", email="Correo electrónico",
               amount="Importe solicitado", term="Plazo", months="meses", purpose="Finalidad del préstamo",
               docs="Se adjuntan: extractos bancarios de marzo a mayo de 2027, impuesto sobre sociedades 2026."),
    "it": dict(title="Richiesta di finanziamento alle imprese - Calder Bank", company="Ragione sociale",
               reg="Registro", founded="Data di costituzione", contact="Referente", email="E-mail",
               amount="Importo richiesto", term="Durata", months="mesi", purpose="Finalità del finanziamento",
               docs="Allegati: estratti conto da marzo a maggio 2027, dichiarazione dei redditi 2026."),
}

TAX = {
    "en": ("Company Tax Return CT600 - accounting period 2026", "Turnover", "Profit before tax", "Total assets"),
    "de": ("Körperschaftsteuererklärung 2026 - Anlage GuV", "Umsatzerlöse", "Jahresüberschuss", "Bilanzsumme"),
    "fr": ("Liasse fiscale 2026 - formulaire 2033-B", "Chiffre d'affaires net", "Résultat fiscal", "Total du bilan"),
    "es": ("Impuesto sobre Sociedades 2026 - modelo 200", "Importe neto de la cifra de negocios",
           "Resultado antes de impuestos", "Total activo"),
    "it": ("Dichiarazione dei redditi 2026 - Modello Redditi SC", "Ricavi delle vendite e delle prestazioni",
           "Utile ante imposte", "Totale attivo"),
}

STYLE = {"en": "dot", "de": "de", "fr": "fr", "es": "de", "it": "de"}
SIGN = {"GBP": "£", "EUR": "€", "CHF": "CHF"}


def form_lines(a):
    L = LABELS[a["lang"]]
    return [
        L["title"], "",
        f"{L['company']}: {a['company']}",
        f"{a['reg_text']}",
        f"{L['founded']}: {a['claimed']}",
        f"{L['contact']}: {a['contact']}",
        f"{L['email']}: {a['email']}",
        f"{L['amount']}: {a['amount_text']}",
        f"{L['term']}: {a['term']} {L['months']}",
        f"{L['purpose']}: {a['purpose']}", "",
        L["docs"],
    ]


def tax_lines(a):
    title, turn, profit, assets = TAX[a["lang"]]
    st = "ch" if a["ccy"] == "CHF" else STYLE[a["lang"]]
    sign = SIGN[a["ccy"]]
    t = a["turnover"] * 100
    return [
        title, "",
        f"{a['company']} - {a['reg_text']}", "",
        f"{turn}: {money(t, st)} {sign}",
        f"{profit}: {money(t // 11, st)} {sign}",
        f"{assets}: {money(t * 7 // 10, st)} {sign}",
    ]


POLICY = """
# Calder Bank: lending to small businesses (policy of June 2027)

## 1. What an application needs

Three documents: the application form, the company's bank statements for
March, April and May 2027 (`statement.csv`), and its tax return for 2026.

If a document is missing, or the registration number on the form is not
found at the registry, the applicant is asked for it: one request per
application, all the requests sent together, and their replies waited for.
An applicant who withdraws is decided `withdrawn`. A reply that does not
give what was asked is declined `incomplete`.

## 2. Screening

In this order; the first that applies decides.

1. **Registry.** The company is looked up at the registry by its country
   and registration number. A company whose status is not `active` is
   declined `kyc_failed`.
2. **Age.** A company registered (by the registry's date, whatever the form
   says) less than 24 full months before the run date is declined
   `too_young`.
3. **Purpose.** These purposes are excluded and declined
   `excluded_purpose`: crypto-assets (buying, mining, trading or holding
   them); gambling; weapons; buying land or buildings to sell them on.
   (Buying the premises the company itself works in is not excluded.)
4. **Revenue.** The revenue in the statements over the three months, times
   four, against the turnover in the tax return, both in the statement's
   currency: above 1.6 times the turnover, or below half of it, is declined
   `inconsistent_revenue`.

Only an application that passes all four has its credit report bought.

## 3. Credit report

A credit report costs EUR 25 and is bought once per company.

- A default in the report in 2022 or later is declined `prior_default`.
- The score gives the grade and the yearly rate:

| Score | Grade | Rate |
|---|---|---|
| 750 and above | A | 5.40% |
| 650 to 749 | B | 7.20% |
| 560 to 649 | C | 9.60% |
| below 560 | declined `low_credit_score` | |

## 4. Cash flow

Each transaction of the statements is one of: `revenue` (money in from
customers), `payroll`, `rent`, `supplies` (goods, materials, services and
equipment for the business), `tax`, `loan_repayment`, `financing` (a loan
or credit line paid out to the company), `internal_transfer` (between the
company's own accounts, in or out), `other` (any other running cost:
telephone, insurance, bank fees...).

- **NOCF**, the monthly net operating cash flow: (revenue - payroll - rent -
  supplies - tax - other) / 3, each the sum of its transactions as a
  positive amount. `loan_repayment`, `financing` and `internal_transfer`
  are left out. A statement in another currency than EUR is converted with
  `rates.json` (EUR per 100 units): NOCF in its currency, then converted,
  rounded to the cent (a half up) once, at the end.
- **EDS**, the existing debt service: `monthly_debt_service_eur` in the
  report.
- **P**, the monthly payment of a loan of A euros over n months at the
  yearly rate r: P = A x i / (1 - (1 + i)^-n), with i = r / 12, rounded to
  the cent (a half up).
- **DSCR** = NOCF / (EDS + P), written with two decimals.

A DSCR of 1.25 or more: the amount asked is approved (`approve`).

Otherwise, a counteroffer: the largest whole thousand of euros, not above
the amount asked, for which NOCF >= 1.25 x (EDS + P), at the same rate and
term. If it is at least EUR 10,000 and at least 30% of the amount asked,
the decision is `counteroffer` with that amount; if not, the application is
declined `insufficient_cash_flow`.

## 5. The underwriter

An approval or counteroffer above EUR 250,000, or at grade C, is put to the
underwriter, who approves or declines each. One the underwriter declines is
declined `underwriter_declined`.

## 6. Letters

Every applicant is written a letter, in the language of their application,
to the address on it:

- approved or counteroffered: the amount, the yearly rate, the term and
  the monthly payment (for a counteroffer, that it is less than asked, and
  why);
- declined: that it is declined and why, in plain words (a score is never
  written in a letter);
- withdrawn: that the withdrawal is noted.

## 7. The credit committee

The day's report for the credit committee gives each application's decision,
the total lent (approved and counteroffered amounts), the sum of the
monthly payments, and the bureau fees paid.
"""

REQUEST = """
# Run request

- Run date: 2027-06-14
- Asked by: Morag Quinn, head of small-business lending (m.quinn@calder-bank.example)
- Underwriter: Tobias Brandt
- Credit committee: credit-committee@calder-bank.example
"""


def main():
    rnd = random.Random(20270614)
    shutil.rmtree(DATA, ignore_errors=True)
    shutil.rmtree(LATE, ignore_errors=True)
    os.makedirs(APPS)
    hidden = {"categories": {}, "replies": {}}
    db = {"companies": {}, "reports": {}}
    for a in A:
        d = os.path.join(APPS, a["id"])
        os.makedirs(d)
        lines = form_lines(a)
        if a["form"] == "md":
            open(os.path.join(d, "application.md"), "w").write(
                "# " + lines[0] + "\n\n" + "\n".join(f"- {l}" if l and not l.startswith("Enclosed") and l not in (LABELS[a['lang']]['docs'],) else l for l in lines[2:]) + "\n")
        elif a["form"] == "pdf":
            pdf(os.path.join(d, "application.pdf"), lines)
        else:
            docx(os.path.join(d, "application.docx"), lines)
        tx = transactions(a, rnd)
        hidden["categories"][a["id"]] = [l[3] for l in tx]
        if not a.get("no_statement"):
            open(os.path.join(d, "statement.csv"), "w", encoding="utf-8").write(statement(a, tx))
        tdir = d
        if a.get("late_tax"):
            tdir = os.path.join(LATE, a["id"])
            os.makedirs(tdir, exist_ok=True)
        if a["tax"] == "pdf":
            pdf(os.path.join(tdir, "tax_return.pdf"), tax_lines(a))
        else:
            docx(os.path.join(tdir, "tax_return.docx"), tax_lines(a))
        key = f"{a['country']}/{''.join(ch for ch in a['reg'] if ch.isalnum()).upper()}"
        db["companies"][key] = {"name": a["company"], "registered_on": a["founded"],
                                "status": a.get("status", "active"), "country": a["country"],
                                "flaky": bool(a.get("registry_flaky"))}
        db["reports"][key] = {**a["bureau"], "flaky": bool(a.get("report_flaky"))}
    hidden["replies"] = {
        "A03": {"text": "Bonjour,\n\nVeuillez trouver ci-joint notre liasse fiscale 2026, oubliée lors de l'envoi du dossier. "
                        "Toutes nos excuses.\n\nCordialement,\nHélène Marchand", "files": ["tax_return.pdf"]},
        "A06": {"text": "Bonjour,\n\nToutes nos excuses : une erreur s'est glissée dans le formulaire. Notre numéro SIREN "
                        "est le 803 512 447 (et non 803 512 474, deux chiffres ont été inversés).\n\nBien à vous,\nJulien Vasseur",
                "files": []},
        "A10": {"text": "Buongiorno,\n\nnel frattempo abbiamo ottenuto un finanziamento dalla nostra banca di zona e "
                        "preferiamo ritirare la domanda. Grazie comunque per la disponibilità.\n\nCordiali saluti,\nMarta Fontana",
                "files": []},
    }
    json.dump(hidden, open(os.path.join(HERE, "hidden.json"), "w"), ensure_ascii=False, indent=1)
    json.dump(db, open(os.path.join(HERE, "bureau_db.json"), "w"), ensure_ascii=False, indent=1)
    open(os.path.join(DATA, "policy.md"), "w").write(POLICY.lstrip())
    open(os.path.join(DATA, "request.md"), "w").write(REQUEST.lstrip())
    json.dump({"eur_per_100": RATES, "as_of": RUN_DATE},
              open(os.path.join(DATA, "rates.json"), "w"), indent=2)


if __name__ == "__main__":
    main()
