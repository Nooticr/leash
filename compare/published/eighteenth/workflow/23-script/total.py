import json, sys
given = json.load(sys.stdin)
print(json.dumps({"total": sum(l["count"] * l["cents"] for l in given["lines"]), "currency": given["currency"]}))
