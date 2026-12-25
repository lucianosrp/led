// The days a series falls on, as text ("2026-12-25").

const text = (t) => new Date(t).toISOString().slice(0, 10);

// The next of a series. `on` is the day of the month it is meant for: the 31st
// is the 28th in February, and the 31st again in March. The server (core/src/day.rs)
// does the same; both are held to core/tests/days.json.
export function nextDay(day, every, on) {
  const [y, m, d] = day.split("-").map(Number);
  if (every === "week") return text(Date.UTC(y, m - 1, d + 7));
  if (every === "fortnight") return text(Date.UTC(y, m - 1, d + 14));
  const month = m - 1 + (every === "year" ? 12 : 1);
  // day 0 is the last one of the month before
  const last = new Date(Date.UTC(y, month + 1, 0)).getUTCDate();
  return text(Date.UTC(y, month, Math.min(on, last)));
}

// The first one after `day` that isn't over yet.
export function upcoming(day, every, today) {
  const on = Number(day.slice(8));
  let next = nextDay(day, every, on);
  while (next < today) next = nextDay(next, every, on);
  return next;
}
