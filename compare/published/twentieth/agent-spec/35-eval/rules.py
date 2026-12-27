import re
def answer(t):
    if t["agent"] == "answerer":
        q = t["messages"][0]["text"]; a = "Zürich" if "largest" in q else "Bern" if "capital" in q else "Genève"
        return {"text": "", "calls": [{"id": "1", "name": "submit", "args": {"answer": a}}]}
    m = re.search(r"Round (\d). Do `(.*?)` and `(.*?)`", t["messages"][0]["text"]); r, x, y = int(m[1]), m[2], m[3]
    same = x == y or (t["agent"] != "judge_c" and r != 2)          # judge_c is strict; the second round of any is unsure
    return {"text": "", "calls": [{"id": "1", "name": "submit", "args": {"v": {"same": same, "why": f"{t['agent']}: {x}/{y}"}}}]}
