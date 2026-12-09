# Public demo instance

A Matoversikt instance with about two years of generated receipts (`tools/demo/seed_demo.py`) and a
read-only `demo` account whose login is shown on the sign-in page. Planned at
https://matdemo.furumo.eu.

## How read-only works

- `DEMO_LOGIN=username:password` shows the login on the sign-in page with an "Open the demo"
  button, and makes that account read-only.
- `READ_ONLY_USERS=a,b` makes more accounts read-only without showing their login.
- The backend refuses every request from a read-only account that could change something (anything
  but GET/HEAD, except logging out) with `403 read_only`. The UI hides the upload buttons and shows
  a "read-only" note; other edit controls show the translated error if used.
- Product catalogue, tags and stores are shared between accounts, so a read-only account can't
  change those either.

## Setting it up (on the demo server)

1. Get the code and configure it:

   ```sh
   git clone <repo> matdemo && cd matdemo
   cp deploy/demo/demo.env.example .env    # set POSTGRES_PASSWORD; leave DEMO_LOGIN commented out
   docker compose -f compose.yml -f deploy/demo/compose.demo.yml up -d --build
   ```

2. Fill it with demo data. On a fresh instance the `demo` account becomes the first (admin) account:

   ```sh
   python3 tools/demo/seed_demo.py --url http://127.0.0.1:8081 --username demo --password demo1234
   docker compose logs -f worker    # wait until the receipts are processed (a minute or two)
   ```

3. Make the account read-only and show its login: uncomment `DEMO_LOGIN=demo:demo1234` in `.env`,
   then recreate the containers. The mock LLM is no longer needed:

   ```sh
   docker compose -f compose.yml -f deploy/demo/compose.demo.yml up -d
   docker compose -f compose.yml -f deploy/demo/compose.demo.yml stop mock-llm
   ```

4. Put nginx in front: `deploy/demo/nginx.conf` (get a certificate for matdemo.furumo.eu first).

## Keeping it fresh

The data ends on the day it was seeded, so "this month" gets emptier over time. To refresh, start
over with empty volumes (this deletes the demo database and uploads):

```sh
docker compose -f compose.yml -f deploy/demo/compose.demo.yml down -v
# comment out DEMO_LOGIN in .env again, then repeat steps 1-3
```

While `DEMO_LOGIN` is set, nobody can change anything on the instance, the admin included (the
demo account is the only account). Comment it out to make changes, then set it again.
