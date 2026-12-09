"""Mock OpenAI-compatible LLM for testing the pipeline end to end.

Receipt extraction: parses the PDF text it is given (format produced by make_pdf.py):
  first line = chain + store, "DATO yyyy-mm-dd hh:mm", item lines "TEXT ... PRICE", "TOTALT x".
Images get a fixed Rema receipt. Product normalization: heuristics on the line text, or the entry
from an optional catalogue file (mock_llm.py <port> [catalogue.json], see tools/demo/).
"""
import json, os, re, sys
from http.server import BaseHTTPRequestHandler, HTTPServer

TAGS = {"jarlsberg": ["cheese"], "ost": ["cheese"], "melk": ["milk"], "banan": ["fruit"],
        "brød": ["bread"], "kjøttdeig": ["minced-meat"], "pose": ["bags"], "cola": ["soft-drinks"]}
CATALOGUE = {}

def extract_from_text(text):
    lines = [l.strip() for l in text.splitlines() if l.strip()]
    out = {"store_name": None, "chain": None, "store_address": None, "org_number": None,
           "purchased_at": None, "total": None, "lines": []}
    out["store_name"] = lines[0]
    out["chain"] = lines[0].split()[0].title()
    for l in lines[1:]:
        if l.startswith("DATO"):
            out["purchased_at"] = l[5:].strip(); continue
        if l.startswith("ORG"):
            out["org_number"] = l.split()[-1]; continue
        m = re.match(r"(.+?)\s+(-?\d+[.,]\d\d)$", l)
        if not m:
            continue
        name, price = m.group(1).strip(), float(m.group(2).replace(",", "."))
        if name.startswith("TOTALT"):
            out["total"] = price; continue
        qty, unit = 1, "pcs"
        w = re.search(r"(\d+[.,]\d+) KG X", name)
        if w:
            qty, unit = float(w.group(1).replace(",", ".")), "kg"
            name = name[:w.start()].strip()
        n = re.search(r"\s(\d+) STK X [\d,]+$", name)
        if n:
            qty, name = int(n.group(1)), name[:n.start()].strip()
        out["lines"].append({"text": name, "quantity": qty, "quantity_unit": unit, "unit_price": None,
                             "total_price": price, "is_deposit": name.startswith("PANT")})
    return out

def normalize(user):
    data = json.loads(user.split("Lines:\n", 1)[1])
    cands = json.loads(user.split("Candidate existing products:\n", 1)[1].split("\n\nLines:")[0])
    items = []
    for l in data:
        t = l["text"]
        c = CATALOGUE.get(t.upper())
        if c:
            existing = next((x["id"] for x in cands if x["name"].lower() == c["name"].lower()), None)
            items.append({"index": l["index"], "product_name": c["name"], "brand": c.get("brand"),
                          "unit_kind": c["kind"], "pack_size": c.get("size"), "pack_unit": c.get("unit"),
                          "sold_loose": bool(c.get("loose")), "existing_product_id": existing,
                          "tags": c.get("tags", []), "confidence": c.get("confidence", 0.95)})
            continue
        size = re.search(r"(\d+(?:[.,]\d+)?)\s?(G|KG|L|ML)\b", t)
        name = re.sub(r"\s*\d+(?:[.,]\d+)?\s?(G|KG|L|ML)\b", "", t).strip().capitalize()
        low = t.lower()
        tags = next((v for k, v in TAGS.items() if k in low), [])
        kind = "volume" if size and size.group(2) in ("L", "ML") or "melk" in low or "cola" in low else ("piece" if "pose" in low else "weight")
        existing = next((c["id"] for c in cands if c["name"].lower() == name.lower()), None)
        conf = 0.3 if low.startswith("diverse") else 0.9
        items.append({"index": l["index"], "product_name": name, "brand": None, "unit_kind": kind,
                      "pack_size": float(size.group(1).replace(",", ".")) if size else None,
                      "pack_unit": size.group(2).lower() if size else None,
                      "sold_loose": l["quantity_unit"] == "kg", "existing_product_id": existing,
                      "tags": tags, "confidence": conf})
    return {"items": items}

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, obj):
        b = json.dumps(obj).encode()
        self.send_response(200); self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        self.send({"data": [{"id": "qwen2.5vl:3b"}, {"id": "mock-text"}]})
    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        name = req["response_format"]["json_schema"]["name"]
        user = req["messages"][1]["content"]
        if name == "receipt":
            if isinstance(user, str):
                ans = extract_from_text(user.split("Receipt text:\n\n", 1)[1])
            else:
                ans = extract_from_text("REMA 1000 STORO\nDATO 2026-11-10 12:00\nCOCA COLA 1,5L  32,90\nPANT  3,00\nTOTALT  35,90")
        else:
            ans = normalize(user)
        self.send({"choices": [{"message": {"content": "<think>ok</think>" + json.dumps(ans)}}]})

if len(sys.argv) > 2:
    with open(sys.argv[2], encoding="utf-8") as f:
        CATALOGUE = {c["text"].upper(): c for c in json.load(f)["products"]}
# MOCK_LLM_HOST=0.0.0.0 when it runs in its own container (deploy/demo/compose.demo.yml).
HTTPServer((os.environ.get("MOCK_LLM_HOST", "127.0.0.1"), int(sys.argv[1])), H).serve_forever()
