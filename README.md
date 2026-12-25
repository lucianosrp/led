# led

Shared expenses between people, like Tricount, but yours. Two programs that split money the same way, to the cent:

- **`led`**, a tool for the terminal. Its ledger is one encrypted file on your computer. This page is about it.
- **[led-server](server/README.md)**, a small web app for your own server that installs on a phone. One link, no accounts.

They don't share data yet.

## Install

```
cargo install --git https://github.com/lucianosrp/led led
```

## Adding expenses

```
led <payer> [people...] <amount> <currency> <label> [date] [time]
```

The payer always takes part. Everyone pays the same unless you say otherwise:

| You write | It means |
|---|---|
| `led alice bob 100 USD dinner` | 50 each; bob owes alice 50 |
| `led alice bob carol 234 USD trip` | 78 each |
| `led alice bob:70% 100 USD lunch` | bob owes 70 |
| `led alice bob:80 100 USD dinner` | bob owes 80 |
| `led alice bob:60 carol 100 USD trip` | bob owes 60, the other 40 are split equally |
| `led alice bob:0 100 USD gift` | bob owes nothing |
| `led alice bob 100 USD fancy dinner 2026-06-01 10:00` | on that day, not now |

Money is counted in whole cents (or whole yen), so the parts always add up to the amount. Shares that come to more than
the amount are refused.

A person's name is one word, in any case; quote it if it has a space.

**Short names.** `led alias a alice` makes `led a bob 5 USD tea` work, and `led alias friends bob carol dave` stands for all
three. `led alias list` shows them, `led alias rm a` removes one.

## Who owes whom

```
led balance                    # per currency
led balance USD                # everything in dollars, each expense at the rate of its own day
led balance USD --simplify     # in the fewest payments
led balance alice              # only what concerns alice
led balance --last 20          # only the last 20 expenses
```

Rates come from [Frankfurter](https://frankfurter.dev) (central banks, about 160 currencies). They are fetched when a balance
needs them and kept in the ledger. Weekends and holidays take the rate of the day before; a day without any rate is an
error, never a guess. `led fx pull EURUSD 2021-now` fetches years ahead of time, `led fx status` shows what is there.

## Looking and changing

```
led list --last 10
led show 5                     # one expense, with everyone's part
led search lunch               # in the label, the payer or the date
led status                     # the whole ledger at a glance
led undo                       # take back the last one
led rm 3                       # remove one
led rm bob                     # remove every expense bob is part of
led reidx                      # number them 1, 2, 3... again
```

Whatever changes something shows it first and asks. `-y` doesn't ask, and `-n` (`--dry-run`) only shows. Both work
anywhere on the line.

## Files

`led export csv`, `json` or `led`. The last one writes the lines you would type, and `led import` reads them back:

```
led export led > backup.txt
led import backup.txt
```

One expense per line, `#` starts a comment, quotes keep words together, and `-` reads from stdin (with `-y`). If one line
is wrong, nothing is imported.

## Tricount

```
led tricount pull   https://tricount.com/tAbc123Def456            # its entries, here
led tricount push   https://tricount.com/tAbc123Def456 [--id 42]  # mine, there
led tricount remote https://tricount.com/tAbc123Def456            # what is in it
led tricount rm     https://tricount.com/tAbc123Def456 12345      # remove one there
```

What both sides have already is left out, so either can be repeated. An entry is the same when its day, title, payer and
parts are. Payments and money that came in count too.

Pushing needs the Tricount's own currency, and people who are in it by the same name. What doesn't fit is listed and left
out. Everyone in the Tricount sees what you push or remove.

There is no public Tricount API: this asks the way its own app does, as
[tricount-downloader](https://github.com/MrNachoX/tricount-downloader) and
[tricount-api](https://github.com/elrandar/tricount-api) worked out. It turns old versions of its app away; if that happens,
`LED_TRICOUNT_AGENT` sets the User-Agent of a newer one.

## Where it is kept

In `~/.led/ledger.db`, an SQLite file encrypted with AES-256-GCM by [Turso](https://github.com/tursodatabase/turso). Its key is
in `~/.led/key`, readable only by you. **Keep a copy of the key:** without it the ledger can't be opened. The key next to
the file protects a backup of the ledger alone, not a computer someone else can use.

With 10,000 expenses in three currencies, `import` takes 80 ms and `balance` or `list` 30 ms.

## Working on it

| | |
|---|---|
| `core/` | what both programs need: splitting money, days, exchange rates, reading a Tricount |
| `cli/` | the terminal tool |
| `server/` | the server, and its page in `server/web` |

```
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
```

The page's tests are in [server/README.md](server/README.md#working-on-it).
