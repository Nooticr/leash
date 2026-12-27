"""A person with a browser: opens the link, presses the button, is sent to the service and back."""
import sys, re, html, urllib.request, urllib.parse
first = urllib.request.urlopen(sys.argv[1]); print("COOKIE:", first.headers.get("Set-Cookie")); page = first.read().decode()
import http.cookiejar
urllib.request.install_opener(urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar())))
text = re.sub(r"\s+", " ", html.unescape(re.sub(r"<style.*?</style>|<script.*?</script>|<[^>]+>", " ", page, flags=re.S)))
print("PAGE:", text[:500])
f = re.search(r'<form[^>]*action="([^"]*)"[^>]*>(.*?)</form>', page, re.S); a = re.search(r'<a[^>]*href="([^"]+)"', page)
if f:
    data = {n: v for n, v in re.findall(r'name="([^"]+)"[^>]*value="([^"]*)"', f.group(2))}
    m = re.search(r'method="(\w+)"', f.group(0)); u = urllib.parse.urljoin(sys.argv[1], html.unescape(f.group(1)))
    try: r = urllib.request.urlopen(urllib.request.Request(u, data=urllib.parse.urlencode(data).encode() if m and m.group(1).lower() == "post" else None))
    except urllib.error.HTTPError as e: print("REFUSED:", e.code, re.sub(r"\s+", " ", re.sub(r"<style.*?</style>|<[^>]+>", " ", e.read().decode(), flags=re.S))[:600]); sys.exit()
else: r = urllib.request.urlopen(urllib.parse.urljoin(sys.argv[1], html.unescape(a.group(1))))
print("BACK AT:", re.sub(r"(code|state)=[0-9a-f]+", r"\1=...", r.geturl()), "|", re.sub(r"\s+", " ", html.unescape(re.sub(r"<style.*?</style>|<script.*?</script>|<[^>]+>", " ", r.read().decode(), flags=re.S)))[:300])
