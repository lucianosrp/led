# led-server

Shared expenses for friends, like Tricount, on your own server. One small program with the web page inside it.

- **No accounts.** Open the group's link, tap your name, done.
- **Light.** The whole app is one page of about 20 KB. It opens at once, works offline, and sends what you added when
  you are back online. On a phone it installs to the home screen.
- **Any currency.** Each expense keeps its own currency and that day's rate (about 160 currencies, from
  [Frankfurter](https://frankfurter.dev)). Or type what your bank really charged.
- **Exact.** Money is counted in whole cents, and every expense adds up to its total.
- **Any split.** Equally, by shares (67.75 and 32.25 is fine), by amount, or the group's usual split.
- **Settle up** in the fewest payments. Export to CSV.
- **Comes from Tricount.** Paste a Tricount's share link and all of it is here, to the cent. It is read again every few
  hours, so nobody has to switch on the same day.

## Run it

```
cargo run --release -p led-server -- serve          # http://127.0.0.1:8790, data in ./led-data
cargo run --release -p led-server -- invite Alice   # prints Alice's personal link
```

The first person needs an `invite`. After that they make a group in the app and send its link; whoever joins gets a
personal link of their own. Someone without a link sees nothing and can't make groups.

In a container of 5 MB:

```
docker build -f server/Dockerfile -t led-server .   # from the top folder
```

```yaml
services:
  led:
    image: led-server
    restart: unless-stopped
    init: true
    read_only: true
    cap_drop: [ALL]
    environment:
      LED_URL: https://led.example
      LED_PROXY: "1"           # only behind Cloudflare's tunnel: trusts CF-Connecting-IP
    ports: ["8790:8790"]
    volumes: ["./data:/data"]  # writable by 568:568
```

It speaks plain HTTP, so put it behind something that speaks HTTPS (a Cloudflare tunnel, Caddy, Tailscale). Installing
and working offline need HTTPS.

`led-server backup FILE` writes a copy of the database while the server runs.

## Links are keys

- A **group's link** (`/g/…`) lets anyone who has it see the group's name and people, and join. "Make a new link" in the
  app shuts the old one.
- A **personal link** (`/u/…`) *is* the person: it opens all their groups. The server keeps only its hash.
- Everyone in a group can change anything in it, as in Tricount. Every version of an expense is kept in the `history` table.
- When the last person leaves a group, it is deleted for good.

The page loads nothing from other sites. The server asks Frankfurter for rates and sends it nothing but days and
currency codes.

Another program can read a person's groups with `GET /api/groups` and `Authorization: Bearer KEY` (the last part of the
personal link). It changes nothing, and the answer holds no links.

## From Tricount

"Bring a Tricount here" reads it the way Tricount's own app does, since there is no public API. It only reads: nothing is
ever changed there. Entries keep Tricount's own totals and parts. One that Tricount counts in another currency than its
own (some tools write those) is converted at that day's rate.

While the group stays connected, an entry added, changed or deleted in Tricount follows here; what you add here stays
here. If Tricount turns the reader away (it does that to old versions of its app), the group says since when, and
`LED_TRICOUNT_AGENT` sets the User-Agent of a newer one. "Stop reading it" in the group's settings ends the connection.

## Working on it

| | |
|---|---|
| `src/model.rs` | what a device sends and gets, and the limits |
| `src/store.rs`, `ops.rs`, `read.rs` | the database: tables, changing, reading |
| `src/api.rs`, `http.rs` | the answers, and the plumbing under them |
| `src/fx.rs`, `mirror.rs` | rates by day; groups that follow a Tricount |
| `src/page.rs`, `web/` | the page: modules that become one file |

The API is described at the top of `src/api.rs`. Splitting, days, rates and reading a Tricount are in `../core`, shared with
the terminal tool. `core/src/money.rs` and `web/js/money.js` do the same sums, held to `core/tests/split.json`.

From the top folder:

```
cargo test --workspace
node --test server/tests/money.test.mjs server/tests/sync.test.mjs

# the page in a real Chrome, two people on three devices
cargo build -p led-server && npm install --no-save playwright-core@1
node --test server/tests/page.mjs
```
