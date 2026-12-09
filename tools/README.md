# Development tools

Helpers for testing without a real LLM or real receipts. Not used in production.

- `mock_llm.py <port> [catalogue.json]`: fake OpenAI-compatible server. For PDFs it parses the
  receipt text it is sent (format below); photos get a fixed Rema 1000 receipt. Product
  normalization uses simple heuristics, or the matching entry of the catalogue file if one is given.
  Run the backend with `LLM_BASE_URL=http://127.0.0.1:<port>/v1 RUN_WORKER=true`.
- `make_pdf.py out.pdf "LINE" "LINE" ...`: writes a one-page PDF with a text layer. Format the mock
  understands: first line = store name (chain is the first word), `ORG.NR 123456789`,
  `DATO 2026-09-05 17:42`, item lines `TEXT  PRICE` (weighed: `BANANER 0,834 KG X 29,90  24,94`,
  several: `TINE LETTMELK 1L 2 STK X 24,90  49,80`), negative prices for discounts,
  `PANT` lines for deposits, `TOTALT  247,14`.
- `demo/seed_demo.py`: fills an instance with ~340 demo receipts (Jan 2025 until yesterday) for
  showing what the app can do: ten chains, price rises, promotions, deposits, seasonal items and a
  few receipts for the review queue. Products come from `demo/catalogue.json`. Every receipt says
  "DEMODATA". Deterministic for a given `--seed`; `--out DIR` only writes the PDFs.

Demo data:

```sh
python3 tools/mock_llm.py 18080 tools/demo/catalogue.json &
# backend with LLM_BASE_URL=http://127.0.0.1:18080/v1 RUN_WORKER=true, then:
python3 tools/demo/seed_demo.py --url http://localhost:8080 --username demo --password demo1234
```

On a fresh instance the account becomes the first admin; otherwise the script logs in, or registers
the account if registration is open.
- `shoot.mjs <base-url> <token> <outdir> <light|dark> <width> <path>...`: screenshots pages with
  headless Chrome via the DevTools protocol (no dependencies; needs `google-chrome-stable`).

Example:

```sh
python3 tools/make_pdf.py /tmp/kiwi.pdf "KIWI MAJORSTUEN" "DATO 2026-09-05 17:42" \
  "JARLSBERG 27% 1KG  149,90" "RABATT  -10,00" "TINE LETTMELK 1L  24,90" "TOTALT  164,80"
python3 tools/mock_llm.py 18080 &
curl -H "Authorization: Bearer $TOKEN" -F file=@/tmp/kiwi.pdf http://localhost:8080/api/v1/receipts
```
