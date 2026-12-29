<h1><img src="app/icon.svg" width="34" alt=""> led</h1>

**A Tricount alternative on your own server.** Split a trip, a flat or a dinner with friends, in any currency. They open a link,
tap their name, and that's it: no account, no app store, no ads.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="app/screenshots/dark.webp">
  <img src="app/screenshots/light.webp" alt="Five screens of led on a phone: all groups, the expenses of a trip to Japan, adding an expense in yen, who pays whom to settle up, and what a flat spent each month">
</picture>

- **Any currency.** Find it by its name or country. An expense in yen stays in yen and counts at that day's rate. Or type what your bank really charged.
- **Any split.** Equally, by shares, by amount, or the group's usual split: 60/40 on the rent, without typing it each time.
- **Settle up** in the fewest payments.
- **See what it costs.** A chart of what the group spent each month, or each day of a trip, with your part of it. Tap a month
  for its largest expenses.
- **The rent adds itself.** Set an expense to repeat every week, two weeks, month or year.
- **Search as you type.** `rent december`, `sushi bo` or `18,700`, in one group or all of them, with what it came to.
- **Works offline.** Add an expense on the plane, and it is sent when you land.
- **Light.** The whole app is one download of 26 KB, and opens at once.
- **Yours.** The data is one file on your server. The app loads nothing from other sites and tracks nobody. Export to CSV at any time.

## On your phone

1. Open the link you were sent, and tap your name.
2. **iPhone:** in Safari, *Share*, then *Add to Home Screen*. **Android:** in Chrome, the menu, then *Add to Home screen*.

It then opens like any other app. On a computer the same link shows your groups and one of them side by side, `n` adds an
expense and `/` searches.

## Coming from Tricount?

Tap *New group*, then *Bring a Tricount here*, and paste its share link. Every expense comes along, to the cent. led only reads,
so nothing changes in Tricount. It looks again every few hours, so not everyone has to switch on the same day.

How they compare, as of December 2026:

| | led | Tricount |
|---|---|---|
| Friends join without an app | yes, in the browser | [iOS and Android app](https://www.tricount.com/) |
| Works offline | yes | yes |
| Several currencies | yes, by the day's rate or your bank's | yes |
| The group's usual split is remembered | yes | [not at the moment](https://help.tricount.com/articles/what-happened-with-tricount-premium) |
| Repeating expenses | yes | [each one by hand](https://tricount.com/splitwise-vs-tricount) |
| Export | CSV | [no longer](https://help.tricount.com/articles/what-happened-with-tricount-premium) |
| Open source, on your own server | yes | no |
| Photos of receipts | not yet | yes |
| Totals by category | not yet | [yes](https://help.tricount.com/articles/tricount-spending-insights) |
| Payment requests | no | yes |
| Nothing to set up | someone runs the server | yes |

led is not affiliated with Tricount or bunq.

## Run it

One person runs the server for everyone. It is a single program, in a container of 5 MB:

```
git clone https://github.com/lucianosrp/led && cd led
docker build -f server/Dockerfile -t led-server .
docker run -d --name led -p 8790:8790 -v led:/data -e LED_URL=https://led.example led-server
docker exec led /led-server invite Alice     # prints Alice's personal link
```

Put it behind something that speaks HTTPS, which phones need to install it: a Cloudflare tunnel, Caddy or Tailscale. Everything
else is in [server/README.md](server/README.md).

## In the terminal

There is also [a tool for the terminal](cli/README.md), with an encrypted ledger of its own: `led alice bob 100 USD dinner`.

## Working on it

| | |
|---|---|
| `app/` | the app: plain JavaScript and CSS, without a framework or a build step |
| `server/` | the server, which has the app inside it |
| `core/` | what the server and the terminal tool share: splitting money, days, exchange rates, reading a Tricount |
| `cli/` | the terminal tool |

```
cargo run -p led-server -- serve            # http://127.0.0.1:8790, data in ./led-data
cargo test --workspace
node --test app/tests/*.test.mjs

# the app in a real Chrome, two people on three devices
cargo build -p led-server && npm install --no-save playwright-core@1
node --test app/tests/app.mjs
node app/tests/screenshots.mjs              # the pictures above
```

`core/src/money.rs` and `app/js/money.js` do the same sums, and are held to the same cases (`core/tests/split.json`). So are
`day.rs` and `days.js` (`core/tests/days.json`).

## Licence

[MIT](LICENSE)
