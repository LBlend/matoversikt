# Development tools

Helpers for testing without a real LLM or real receipts. Not used in production.

- `mock_llm.py <port>`: fake OpenAI-compatible server. For PDFs it parses the receipt text it is
  sent (format below); photos get a fixed Rema 1000 receipt. Product normalization uses simple
  heuristics. Run the backend with `LLM_BASE_URL=http://127.0.0.1:<port>/v1 RUN_WORKER=true`.
- `make_pdf.py out.pdf "LINE" "LINE" ...`: writes a one-page PDF with a text layer. Format the mock
  understands: first line = store name (chain is the first word), `ORG.NR 123456789`,
  `DATO 2026-09-05 17:42`, item lines `TEXT  PRICE` (weighed: `BANANER 0,834 KG X  24,94`),
  negative prices for discounts, `TOTALT  247,14`.
- `shoot.mjs <base-url> <token> <outdir> <light|dark> <width> <path>...`: screenshots pages with
  headless Chrome via the DevTools protocol (no dependencies; needs `google-chrome-stable`).

Example:

```sh
python3 tools/make_pdf.py /tmp/kiwi.pdf "KIWI MAJORSTUEN" "DATO 2026-09-05 17:42" \
  "JARLSBERG 27% 1KG  149,90" "RABATT  -10,00" "TINE LETTMELK 1L  24,90" "TOTALT  164,80"
python3 tools/mock_llm.py 18080 &
curl -H "Authorization: Bearer $TOKEN" -F file=@/tmp/kiwi.pdf http://localhost:8080/api/v1/receipts
```
