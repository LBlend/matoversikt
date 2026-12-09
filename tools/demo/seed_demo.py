"""Fills an instance with demo receipts: about two years of a household's grocery shopping.

Generates receipt PDFs (format of tools/make_pdf.py) from tools/demo/catalogue.json and uploads
them through the normal API, so they go through the real pipeline. Run the backend against the mock
LLM with the same catalogue, so lines become proper products with brands, sizes and tags:

    python3 tools/mock_llm.py 18080 tools/demo/catalogue.json &
    LLM_BASE_URL=http://127.0.0.1:18080/v1 RUN_WORKER=true cargo run -- serve
    python3 tools/demo/seed_demo.py --url http://localhost:8080 --username demo --password demo1234

On a fresh instance the account is created as the first admin; otherwise it logs in.
The output is deterministic for a given --seed, so running it again only re-uploads duplicates
(which the server skips). Use --out DIR to only write the PDFs.

What the data shows: weekday top-ups at Kiwi/Rema, Friday taco, big Saturday shops at Coop
Extra/Obs/Meny/Jacobs, a monthly stock-up at Gigaboks, Holdbart online orders, Sunday Joker trips,
a July holiday with shopping at Matkroken, Christmas food in December, seasonal items,
price differences between chains, price rises on 1 February and 1 July with different rates per
category, promotions (RABATT lines), bottle deposits (PANT) and a few receipts for the review queue.
All prices are made up. Every receipt is marked "DEMODATA".
"""
import argparse, datetime as dt, json, os, random, sys, urllib.error, urllib.request, uuid

HERE = os.path.dirname(os.path.abspath(__file__))

# key: (store name printed on the receipt, price factor vs Kiwi)
STORES = {
    "kiwi": ("KIWI MAJORSTUEN", 1.00),
    "rema": ("REMA 1000 BISLETT", 0.99),
    "extra": ("COOP EXTRA STORO", 0.985),
    "obs": ("COOP OBS LILLESTRØM", 0.965),
    "meny": ("MENY ULLEVÅL", 1.11),
    "joker": ("JOKER ST. HANSHAUGEN", 1.16),
    "giga": ("GIGABOKS", 0.96),
    "jacobs": ("JACOBS HOLTET", 1.22),
    "matkroken": ("MATKROKEN", 1.08),  # near the holiday cabin
    "holdbart": ("HOLDBART NETTBUTIKK", 0.65),  # online, surplus food near its best-before date
}
# What the online surplus shop sells: long-life goods only, nothing fresh or weighed, no beer.
LONG_LIFE = {"pasta", "canned-goods", "rice-grains", "cereal", "oil-vinegar", "flour-baking", "sugar", "spices",
             "coffee", "tea", "soft-drinks", "water", "juice", "chocolate", "chips", "nuts", "canned-fish",
             "crispbread", "jam", "paper-products", "cleaning", "personal-care"}
TACO = {"TORTILLALEFSER 8STK", "TACO KRYDDERMIKS 28G", "GILDE KJØTTDEIG 14% 400G", "FIRST PRICE KJØTTDEIG 400G",
        "TINE LETTRØMME 18% 300G", "AGURK", "PAPRIKA RØD", "TOMATER", "ISBERGSALAT", "NORVEGIA 26% 1KG",
        "GRANDIOSA ORIGINAL 575G", "KIMS POTETGULL SALT 200G", "SMÅGODT", "COCA-COLA 1,5L", "SOLO 1,5L"}


def money(v):
    return f"{v:.2f}".replace(".", ",")


def shelf(v):
    """Typical Norwegian shelf price: ends in ,90."""
    return max(round(v) - 0.1, 0.9)


def adjustments(d):
    """Number of price-adjustment dates (1 Feb, 1 Jul) since January 2025."""
    n = 0
    for y in range(2025, d.year + 1):
        n += (d >= dt.date(y, 2, 1)) + (d >= dt.date(y, 7, 1))
    return n


def unit_price(p, chain, d):
    if p["price"] < 5:  # bags etc. have a fixed price
        return p["price"]
    n = adjustments(d)
    v = p["price"] * STORES[chain][1] * (1 + p["infl"] / 100) ** (n / 2)
    v *= 1 + random.Random(f"{p['text']}|{chain}|{n}").uniform(-0.03, 0.03)
    return shelf(v)


def available(p, chain, d):
    return ("months" not in p or d.month in p["months"]) and ("only" not in p or chain in p["only"])


def pick(rng, products, chain, d, n, kind):
    pool = []
    for p in products:
        if p["freq"] <= 0 or not available(p, chain, d):
            continue
        if kind == "online" and (p.get("loose") or not LONG_LIFE & set(p["tags"])):
            continue
        w = p["freq"] * p.get("boost", {}).get(str(d.month), 1)
        if kind == "big" and p.get("big"):
            w *= 3
        if kind == "small" and p.get("big"):
            w *= 0.2
        if kind == "taco":
            w = w * 8 if p["text"] in TACO else w * 0.3
        pool.append((p, w))
    chosen = []
    for _ in range(min(n, len(pool))):
        r = rng.uniform(0, sum(w for _, w in pool))
        for i, (p, w) in enumerate(pool):
            r -= w
            if r <= 0:
                chosen.append(p)
                pool.pop(i)
                break
    return chosen


def receipt(rng, products, chain, when, n, kind):
    rows, total = [], 0.0
    for p in pick(rng, products, chain, when.date(), n, kind):
        price = unit_price(p, chain, when.date())
        if p.get("loose"):
            kg = round(rng.uniform(*p["kg"]), 3)
            amount = round(kg * price, 2)
            weight = f"{kg:.3f}".replace(".", ",")
            rows.append((f"{p['text']} {weight} KG X {money(price)}", amount))
            q = 1
        else:
            q = 1
            if p.get("qty", 1) > 1 and rng.random() < 0.35:
                q = rng.randint(2, p["qty"])
            amount = round(q * price, 2)
            rows.append((f"{p['text']} {q} STK X {money(price)}" if q > 1 else p["text"], amount))
        week = when.isocalendar()[1]
        if p["price"] >= 15 and random.Random(f"promo|{p['text']}|{chain}|{when.year}|{week}").random() < 0.08:
            off = -float(max(3, round(amount * rng.uniform(0.15, 0.3))))
            rows.append(("RABATT", off))
            amount += off
        total += amount
        if p.get("pant"):
            rows.append(("PANT", p["pant"] * q))
            total += p["pant"] * q
    if kind == "big" or (kind in ("small", "taco") and rng.random() < 0.3):
        bags = 1 if kind == "small" else rng.randint(1, 3)
        rows.append((f"BÆREPOSE {bags} STK X 2,00" if bags > 1 else "BÆREPOSE", 2.0 * bags))
        total += 2.0 * bags
    printed = round(total, 2)
    if rng.random() < 0.015:  # total that doesn't match the lines -> review queue
        printed += 10.0
    lines = [STORES[chain][0], "", f"DATO {when:%Y-%m-%d %H:%M}", ""]
    lines += [f"{text:<44}{money(amount):>10}" for text, amount in rows]
    lines += ["-" * 54, f"{'TOTALT':<44}{money(printed):>10}", "", "BETALT MED BANKKORT", "",
              "DEMODATA - IKKE EN EKTE KVITTERING"]
    return lines


def trips(rng, start, end):
    """Yields (chain, datetime, number of items, kind)."""
    d = start
    while d <= end:
        wd = d.weekday()
        holiday = d.month == 7 and 7 <= d.day <= 27
        at = lambda lo, hi: dt.datetime.combine(d, dt.time(rng.randint(lo, hi), rng.randint(0, 59)))
        if not holiday:
            if wd < 4 and rng.random() < 0.4:
                yield ("kiwi" if rng.random() < 0.65 else "rema"), at(15, 20), rng.randint(3, 9), "small"
            if wd == 4 and rng.random() < 0.6:
                yield ("rema" if rng.random() < 0.5 else "kiwi"), at(15, 18), rng.randint(5, 10), "taco"
            if wd == 5 and rng.random() < 0.85:
                r = rng.random()
                if d.day <= 7:
                    chain = "obs"
                elif 15 <= d.day <= 21:
                    chain = "giga"  # monthly stock-up
                else:
                    chain = "extra" if r < 0.45 else "kiwi" if r < 0.75 else "meny" if r < 0.9 else "jacobs"
                yield chain, at(10, 15), rng.randint(14, 26), "big"
            if wd == 5 and 22 <= d.day <= 28 and rng.random() < 0.5:  # a nice dinner once a month
                yield "jacobs", at(15, 17), rng.randint(4, 8), "small"
            if wd == 6 and rng.random() < 0.25:
                yield "joker", at(11, 19), rng.randint(1, 4), "small"
            if wd == 1 and d.isocalendar()[1] % 6 == 0:  # online order every six weeks
                yield "holdbart", at(19, 22), rng.randint(10, 18), "online"
        elif rng.random() < (0.6 if wd == 5 else 0.3):  # summer holiday: the shop near the cabin
            yield "matkroken", at(10, 18), rng.randint(5, 16), "small"
        if d.month == 12 and 18 <= d.day <= 23 and wd < 5:
            yield ("meny" if d.day % 2 else "extra"), at(14, 19), rng.randint(10, 18), "big"
        d += dt.timedelta(days=1)


def pdf(lines):
    """One-page PDF with a text layer (same as tools/make_pdf.py)."""
    esc = lambda s: s.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")
    stream = "BT /F1 10 Tf 40 800 Td 12 TL\n" + "".join(f"({esc(l)}) Tj T*\n" for l in lines) + "ET"
    data = stream.encode("latin-1")
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length %d >>\nstream\n" % len(data) + data + b"\nendstream",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>",
    ]
    out, offsets = bytearray(b"%PDF-1.4\n"), []
    for i, o in enumerate(objs, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % i + o + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
    for off in offsets:
        out += b"%010d 00000 n \n" % off
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, xref)
    return bytes(out)


def call(url, path, token=None, body=None, files=None, ok_errors=()):
    headers = {"Authorization": f"Bearer {token}"} if token else {}
    data = None
    if files:
        boundary = uuid.uuid4().hex
        parts = []
        for name, content in files:
            parts.append(f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\n'
                         f"Content-Type: application/pdf\r\n\r\n".encode() + content + b"\r\n")
        data = b"".join(parts) + f"--{boundary}--\r\n".encode()
        headers["Content-Type"] = f"multipart/form-data; boundary={boundary}"
    elif body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url.rstrip("/") + "/api/v1" + path, data=data, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=120) as res:
            return json.loads(res.read() or b"null")
    except urllib.error.HTTPError as e:
        if e.code in ok_errors:
            return None
        sys.exit(f"{path}: HTTP {e.code} {e.read().decode(errors='replace')}")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--url", default="http://localhost:8080")
    ap.add_argument("--username", default="demo")
    ap.add_argument("--password", default="demo1234")
    ap.add_argument("--start", default="2025-01-01")
    ap.add_argument("--end", default=str(dt.date.today() - dt.timedelta(days=1)))
    ap.add_argument("--seed", type=int, default=2025)
    ap.add_argument("--out", help="only write the PDFs to this directory")
    a = ap.parse_args()

    with open(os.path.join(HERE, "catalogue.json"), encoding="utf-8") as f:
        products = json.load(f)["products"]
    rng = random.Random(a.seed)
    receipts = []
    for chain, when, n, kind in trips(rng, dt.date.fromisoformat(a.start), dt.date.fromisoformat(a.end)):
        name = f"{when:%Y-%m-%d-%H%M}-{chain}.pdf"
        receipts.append((name, pdf(receipt(rng, products, chain, when, n, kind))))
    print(f"{len(receipts)} receipts from {a.start} to {a.end}")

    if a.out:
        os.makedirs(a.out, exist_ok=True)
        for name, content in receipts:
            with open(os.path.join(a.out, name), "wb") as f:
                f.write(content)
        print(f"written to {a.out}")
        return

    creds = {"username": a.username, "password": a.password, "token_name": "demo-seed"}
    config = call(a.url, "/auth/config")
    if config["needs_setup"]:
        token = call(a.url, "/auth/setup", body=creds)["token"]
        print(f"created admin account {a.username!r}")
    else:
        res = call(a.url, "/auth/login", body=creds, ok_errors=(401,))
        if res is None and not config["registration_open"]:
            sys.exit(f"login as {a.username!r} failed and registration is closed")
        if res is None:
            res = call(a.url, "/auth/register", body=creds)
            print(f"registered account {a.username!r}")
        token = res["token"]
    new = dup = 0
    for i in range(0, len(receipts), 10):
        for r in call(a.url, "/receipts", token, files=receipts[i:i + 10]):
            if r.get("error"):
                print(f"{r.get('filename')}: {r['error']}")
            elif r.get("duplicate"):
                dup += 1
            else:
                new += 1
        print(f"\ruploaded {min(i + 10, len(receipts))}/{len(receipts)}", end="", flush=True)
    print(f"\n{new} new, {dup} already there. The worker processes them in the background.")


if __name__ == "__main__":
    main()
