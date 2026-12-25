# The led server

It keeps the groups and serves [the app](../README.md), which is built into it. One program, one SQLite file.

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

## What repeats

An expense set to repeat is added again on its day, just after midnight UTC, like any other: at that day's rate, and with
the split and amount of the one before it. The newest one carries the series on, so changing it changes those that follow, and
deleting it ends them. Days missed while the server was down are added when it is back.

## From Tricount

"Bring a Tricount here" reads it the way Tricount's own app does, since there is no public API. It only reads: nothing is
ever changed there. Entries keep Tricount's own totals and parts. One that Tricount counts in another currency than its
own (some tools write those) is converted at that day's rate.

While the group stays connected, an entry added, changed or deleted in Tricount follows here; what you add here stays
here. If Tricount turns the reader away (it does that to old versions of its app), the group says since when, and
`LED_TRICOUNT_AGENT` sets the User-Agent of a newer one. "Stop reading it" in the group's settings ends the connection.

## Its parts

| | |
|---|---|
| `src/model.rs` | what a device sends and gets, and the limits |
| `src/store.rs`, `ops.rs`, `read.rs` | the database: tables, changing, reading |
| `src/api.rs`, `http.rs` | the answers, and the plumbing under them |
| `src/fx.rs`, `mirror.rs`, `repeat.rs` | rates by day; groups that follow a Tricount; expenses that repeat |
| `src/page.rs` | makes one file of the app's modules in `../app` |

The API is described at the top of `src/api.rs`. How to test is in [the main README](../README.md#working-on-it).
