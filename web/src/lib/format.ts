import type { Lang } from "./prefs";

/** Tokens: plain integer up to 99,999, compact above ("120 mil", "1,2 mi"), design §5.6.3. */
export function fmtTokens(n: number, lang: Lang) {
  if (n <= 99_999) return new Intl.NumberFormat(lang).format(n);
  return new Intl.NumberFormat(lang, { notation: "compact", maximumFractionDigits: 1 }).format(n);
}

const usd = (lang: Lang, digits: number, max = digits) =>
  new Intl.NumberFormat(lang, { style: "currency", currency: "USD", minimumFractionDigits: digits, maximumFractionDigits: max });

/**
 * Micro-USD as money (USD only in M1, plan D5). Footer rule: 2 places from 0.01, 4 below,
 * "< US$ 0.0001" under that; `precise` (usage popover) shows up to 6 places.
 */
export function fmtMoney(musd: number, lang: Lang, precise = false) {
  const v = musd / 1_000_000;
  if (precise) return usd(lang, 2, 6).format(v);
  if (v === 0 || v >= 0.01) return usd(lang, 2).format(v);
  if (v >= 0.0001) return usd(lang, 4).format(v);
  return `< ${usd(lang, 4).format(0.0001)}`;
}

/** Catalog price (µUSD per million tokens) as a plain number of dollars per million: "3,00". */
export function fmtPricePerM(musdPerM: number, lang: Lang) {
  return new Intl.NumberFormat(lang, { minimumFractionDigits: 2, maximumFractionDigits: 4 }).format(musdPerM / 1_000_000);
}

export function fmtTime(iso: string, lang: Lang) {
  return new Intl.DateTimeFormat(lang, { hour: "2-digit", minute: "2-digit" }).format(new Date(iso));
}

/** A calendar date. `YYYY-MM-DD` is read as a local day, never shifted by the UTC offset. */
export function fmtDate(isoOrDay: string, lang: Lang, opts: Intl.DateTimeFormatOptions = { dateStyle: "short" }) {
  const d = /^\d{4}-\d{2}-\d{2}$/.test(isoOrDay) ? new Date(`${isoOrDay}T12:00:00`) : new Date(isoOrDay);
  return new Intl.DateTimeFormat(lang, opts).format(d);
}

export function isToday(iso: string) {
  return localDay(new Date(iso)) === localDay(new Date());
}

/** `YYYY-MM-DD` of a local calendar day. */
export function localDay(d: Date) {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}
