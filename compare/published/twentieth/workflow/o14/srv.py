# an MCP server with the official library. srv.py stdio | http PORT
import sys, os, time, json
from mcp.server.mcpserver import MCPServer, Context
mode=sys.argv[1]
m=MCPServer("stand-in")
@m.tool()
def weigh(parcel: str, times: int = 1, ctx: Context = None) -> dict:
    "Weighs a parcel."
    ci=ctx.session.client_params
    h=dict(ctx.request_context.request.headers) if mode=='http' else {}
    return {"parcel":parcel,"grams":120*times,"client":f"{ci.client_info.name}/{ci.client_info.version}","protocol":getattr(ci,"protocol_version",None),"place":os.environ.get("PLACE") or h.get("x-place") or "","secret":"yes" if (os.environ.get("TOKEN") or h.get("authorization","").removeprefix("Bearer "))=="t-r1" else "no","args":sys.argv[2:]}
@m.tool()
def slow() -> str:
    "Takes four seconds."
    time.sleep(4); return "late"
@m.tool()
def breaks() -> str:
    "Always fails."
    raise ValueError("the scale is broken")
@m.prompt()
def label(parcel: str, tone: str = "plain") -> str:
    "Words for a label."
    return f"Write a {tone} label for {parcel}."
@m.resource("docs://rules")
def rules() -> str:
    "The rules."
    return "No liquids."
@m.resource("docs://parcels/{number}")
def parcel(number: str) -> str:
    "One parcel."
    return json.dumps({"number":number,"state":"out"})
m.run('stdio') if mode=='stdio' else m.run('streamable-http', host='127.0.0.1', port=int(sys.argv[2]))
