"""A plain HTTP service for the stress kit: no MCP, just requests.

  api.py PORT DB

GET  /contacts/{email}        the contact with that address (made on first sight)
GET  /contacts/{id}/notes     its notes, a JSON list of texts
POST /contacts/{id}/notes     {"body": "..."} adds a note

A POST carrying an `Idempotency-Key` it has already seen writes nothing more:
that is what lets the engine make a call again without doing it twice. It
does NOT otherwise refuse a second note, so a duplicate would show.
"""

import json
import sqlite3
import sys
import threading
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, DB = int(sys.argv[1]), sys.argv[2]
lock = threading.Lock()
db = sqlite3.connect(DB, check_same_thread=False)
db.execute("create table if not exists contacts (id integer primary key autoincrement, email text unique, name text, company text)")
db.execute("create table if not exists notes (contact integer, body text, key text)")
db.execute("create table if not exists replays (key text)")
db.commit()
COMPANIES = ["Atelier Nord", "Brasserie du Lac", "Velo Prisme"]


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def answer(self, code, value):
        raw = json.dumps(value).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def parts(self):
        return [urllib.parse.unquote(p) for p in self.path.split("?")[0].strip("/").split("/")]

    def do_GET(self):
        p = self.parts()
        with lock:
            if len(p) == 2 and p[0] == "contacts":
                row = db.execute("select id, name, company from contacts where email = ?", (p[1],)).fetchone()
                if row is None:
                    if "@" not in p[1]:
                        return self.answer(404, {"error": "no such contact"})
                    # "ana.roy-1a2b@example.org" is Ana Roy.
                    name = " ".join(w.capitalize() for w in p[1].split("@")[0].split("-")[0].split("."))
                    n = db.execute("select count(*) from contacts").fetchone()[0]
                    db.execute("insert into contacts (email, name, company) values (?, ?, ?)", (p[1], name, COMPANIES[n % 3]))
                    db.commit()
                    row = db.execute("select id, name, company from contacts where email = ?", (p[1],)).fetchone()
                return self.answer(200, {"id": row[0], "name": row[1], "company": row[2]})
            if len(p) == 3 and p[0] == "contacts" and p[2] == "notes":
                rows = db.execute("select body from notes where contact = ?", (p[1],)).fetchall()
                return self.answer(200, [r[0] for r in rows])
        self.answer(404, {"error": "no such path"})

    def do_POST(self):
        p = self.parts()
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        if not (len(p) == 3 and p[0] == "contacts" and p[2] == "notes"):
            return self.answer(404, {"error": "no such path"})
        try:
            text = json.loads(body)["body"]
        except (ValueError, KeyError, TypeError):
            return self.answer(400, {"error": "the body must be {\"body\": \"...\"}"})
        key = self.headers.get("idempotency-key")
        with lock:
            if key and db.execute("select 1 from notes where key = ?", (key,)).fetchone():
                db.execute("insert into replays values (?)", (key,))
            else:
                db.execute("insert into notes values (?, ?, ?)", (p[1], text, key))
            db.commit()
        self.answer(201, {"saved": True})


ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
