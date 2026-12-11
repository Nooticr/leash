"""The tool server of the stress kit: a real MCP server (the official SDK,
streamable HTTP), whose tools read files and write a SQLite ledger.

`record_entry` is the tool with an effect. It honours the idempotency key
Spina sends in `_meta.idempotencyKey`: the same key twice writes once. It does
NOT otherwise refuse a second row for the same order, so that a duplicate, if
the engine ever causes one, is there to be counted.
"""

import json
import os
import sqlite3
import sys
import threading

from mcp.server.mcpserver import Context, MCPServer

HERE = os.path.dirname(os.path.abspath(__file__))
PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 7900
DB = sys.argv[2] if len(sys.argv) > 2 else os.path.join(HERE, "ledger.sqlite")

lock = threading.Lock()
db = sqlite3.connect(DB, check_same_thread=False)
db.execute(
    "create table if not exists entries (book text, order_id text, total_cents integer, key text)"
)
db.execute("create table if not exists replays (key text)")
db.execute("create table if not exists posts (day text, body text, key text)")
db.commit()


def data(name):
    with open(os.path.join(HERE, "data", name), encoding="utf-8") as f:
        return json.load(f)


server = MCPServer("spina-stress")


@server.tool()
def fetch_page(url: str) -> str:
    """Fetch a web page as text."""
    host = url.split("://")[-1].split("/")[0].lower()
    pages = data("site.json")
    if host not in pages:
        raise ValueError(f"no such site: {host}")
    return pages[host]


@server.tool()
def list_orders() -> str:
    """The orders waiting to be booked, as JSON."""
    return json.dumps(data("orders.json"))


# What the platform saw in the last hour, by the kind of hour it was.
HOURS = {
    "quiet": {"signups": 12, "errors": 0},
    "busy": {"signups": 180, "errors": 3},
    "broken": {"signups": 40, "errors": 55},
    "both": {"signups": 150, "errors": 60},
}


@server.tool()
def read_stats(site: str) -> str:
    """The platform's figures for the last hour, as JSON. `site` is the site's name."""
    kind = site.split("-")[0]
    if kind not in HOURS:
        raise ValueError(f"no such site: {site}")
    return json.dumps({"day": site, **HOURS[kind]})


@server.tool()
def publish_post(day: str, text: str, ctx: Context) -> str:
    """Publish a post on the company's public accounts. `day` is the day it is about."""
    meta = ctx.request_context.meta
    key = None
    if meta is not None:
        key = (getattr(meta, "model_extra", None) or {}).get("idempotencyKey") or (
            meta.get("idempotencyKey") if isinstance(meta, dict) else None
        )
    with lock:
        if key and db.execute("select 1 from posts where key = ?", (key,)).fetchone():
            db.execute("insert into replays values (?)", (key,))
        else:
            db.execute("insert into posts values (?, ?, ?)", (day, text, key))
        db.commit()
    return f"https://social.example/p/{day}"


@server.tool()
def list_tickets() -> str:
    """The support tickets waiting to be sorted, as JSON."""
    return json.dumps(data("tickets.json"))


@server.tool()
def record_entry(book: str, order_id: str, total_cents: int, ctx: Context) -> str:
    """Write one order's total into a ledger book."""
    meta = ctx.request_context.meta
    key = None
    if meta is not None:
        key = (getattr(meta, "model_extra", None) or {}).get("idempotencyKey") or (
            meta.get("idempotencyKey") if isinstance(meta, dict) else None
        )
    with lock:
        if key and db.execute("select 1 from entries where key = ?", (key,)).fetchone():
            db.execute("insert into replays values (?)", (key,))
            db.commit()
            return f"recorded {order_id} in {book}: {total_cents} cents (already written)"
        db.execute("insert into entries values (?, ?, ?, ?)", (book, order_id, total_cents, key))
        db.commit()
    return f"recorded {order_id} in {book}: {total_cents} cents"


@server.tool()
def has_entry(book: str, order_id: str) -> str:
    """Whether a ledger book holds an order, and for how much."""
    with lock:
        rows = db.execute(
            "select total_cents from entries where book = ? and order_id = ?", (book, order_id)
        ).fetchall()
    if not rows:
        return "no"
    return f"yes total={rows[0][0]};"


@server.tool()
def count_entries(book: str) -> str:
    """How many orders a ledger book holds."""
    with lock:
        n = db.execute(
            "select count(distinct order_id) from entries where book = ?", (book,)
        ).fetchone()[0]
    return f"entries={n};"


if __name__ == "__main__":
    server.run(transport="streamable-http", host="127.0.0.1", port=PORT)
