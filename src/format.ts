const UNITS = ["B", "KB", "MB", "GB", "TB", "PB"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** Sizes the way Windows shows them: 1024 to a unit. */
export function formatBytes(n: number): string {
  let unit = 0;
  let value = n;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit++;
  }
  return unit === 0 ? `${Math.round(value)} B` : `${value.toFixed(1)} ${UNITS[unit]}`;
}

/**
 * Figures that are meant to add up, all in the unit of the largest and never above GB,
 * so the sum can be checked by eye: "1,811.4 GB", "1,764.2 GB", "47.2 GB".
 */
export function formatTogether(values: number[]): string[] {
  let unit = 0;
  for (let max = Math.max(0, ...values); max >= 1024 && unit < 3; max /= 1024) unit++;
  const one = { minimumFractionDigits: 1, maximumFractionDigits: 1 };
  return values.map((v) =>
    unit === 0 ? `${Math.round(v)} B` : `${(v / 1024 ** unit).toLocaleString("en-US", one)} ${UNITS[unit]}`,
  );
}

/** "23 Dec 2026" in local time; empty when Windows recorded no date. */
export function formatDate(ms: number): string {
  if (ms <= 0) return "";
  const d = new Date(ms);
  return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`;
}

/** The same with the time: "23 Dec 2026, 09:05". */
export function formatWhen(ms: number): string {
  const d = new Date(ms);
  const two = (n: number) => String(n).padStart(2, "0");
  return ms <= 0 ? "" : `${formatDate(ms)}, ${two(d.getHours())}:${two(d.getMinutes())}`;
}

export function formatCount(n: number): string {
  return n.toLocaleString("en-US");
}

/** "1 item", "2 items". */
export function countOf(n: number, noun: string): string {
  return `${formatCount(n)} ${n === 1 ? noun : `${noun}s`}`;
}

/** "12%", "<1%" for anything below one percent, "0%" for nothing. */
export function share(part: number, whole: number): string {
  if (part <= 0 || whole <= 0) return "0%";
  const percent = (part / whole) * 100;
  return percent < 1 ? "<1%" : `${Math.round(percent)}%`;
}
