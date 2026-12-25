// Money in whole minor units. The server (src/money.rs) does the same sums and
// has the last word; both are held to tests/split.json.

const ZERO = new Set("BIF CLP DJF GNF ISK JPY KMF KRW PYG RWF UGX VND VUV XAF XOF XPF".split(" "));
const THREE = new Set("BHD IQD JOD KWD LYD OMR TND".split(" "));
const digits = c => ZERO.has(c) ? 0 : THREE.has(c) ? 3 : 2;

// Share total out by weight; the units left after rounding down go to the
// largest remainders, earlier people first.
function allocate(total, weights) {
  const w = weights.map(x => BigInt(Math.max(0, x)));
  const sum = w.reduce((a, b) => a + b, 0n);
  if (sum === 0n) return weights.map(() => 0);
  const t = BigInt(total);
  const out = w.map(x => Number(t * x / sum));
  const rest = w.map((x, i) => [t * x % sum, i]).sort((a, b) => a[0] === b[0] ? a[1] - b[1] : a[0] < b[0] ? 1 : -1);
  let left = total - out.reduce((a, b) => a + b, 0);
  for (const [, i] of rest) {
    if (left-- <= 0) break;
    out[i]++;
  }
  return out;
}

const convert = (amount, rate, from, to) => Math.round(amount * rate * 10 ** digits(to) / 10 ** digits(from));

// {mode, of} -> [[member, part]...] in the group's order, or null when it can't be split.
function parts(split, amount, total, order) {
  const who = order.filter(m => m in split.of);
  if (!who.length || who.length !== Object.keys(split.of).length) return null;
  const w = who.map(m => split.mode === "equal" ? 1 : split.mode === "shares" ? Math.round(split.of[m] * 10000) : Math.round(split.of[m]));
  if (w.some(x => !(x >= 0))) return null;
  const sum = w.reduce((a, b) => a + b, 0);
  if (split.mode === "exact" ? sum !== amount : sum === 0) return null;
  const p = allocate(total, w);
  return who.map((m, i) => [m, p[i]]);
}

// What someone typed, in minor units: 12.5, 1,234.50, 1.234,50, 1 234. NaN if it isn't a number.
function toMinor(text, ccy) {
  const d = digits(ccy);
  let s = String(text).replace(/[\s'\u00a0\u202f]/g, "");
  if (!/^[\d.,]+$/.test(s) || !/\d/.test(s)) return NaN;
  const i = Math.max(s.lastIndexOf("."), s.lastIndexOf(","));
  if (i >= 0) {
    const tail = s.length - i - 1;
    const many = s.split(s[i]).length > 2;
    // the last mark is a decimal one unless it repeats, or three digits follow it
    const decimal = !many && !(tail === 3 && d !== 3 && i > 0 && !/^0+$/.test(s.slice(0, i)));
    s = decimal ? s.slice(0, i).replace(/[.,]/g, "") + "." + s.slice(i + 1) : s.replace(/[.,]/g, "");
  }
  return Math.round(Number(s) * 10 ** d);
}

// The fewest sensible payments that bring everyone to zero: equal debts first, then the largest.
function settle(net) {
  const get = [], owe = [];
  for (const [m, v] of Object.entries(net)) if (v > 0) get.push([m, v]); else if (v < 0) owe.push([m, -v]);
  const out = [];
  const pay = (o, g) => {
    const v = Math.min(o[1], g[1]);
    if (v > 0) out.push({ from: o[0], to: g[0], amount: v });
    o[1] -= v;
    g[1] -= v;
  };
  for (const o of owe) {
    const g = get.find(g => g[1] === o[1]);
    if (g) pay(o, g);
  }
  const big = (a, b) => b[1] - a[1];
  for (;;) {
    const o = owe.sort(big)[0], g = get.sort(big)[0];
    if (!o || !g || !o[1] || !g[1]) return out;
    pay(o, g);
  }
}

if (typeof module !== "undefined") module.exports = { digits, allocate, convert, parts, toMinor, settle };
