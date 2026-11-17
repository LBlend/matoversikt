import i18n from "../i18n";

const locale = () => (i18n.language === "en" ? "en-GB" : "nb-NO");

export function nok(value: number | null | undefined, decimals = 2): string {
  if (value == null || Number.isNaN(value)) return "–";
  return new Intl.NumberFormat(locale(), {
    style: "currency",
    currency: "NOK",
    minimumFractionDigits: decimals,
    maximumFractionDigits: decimals,
  }).format(value);
}

export function num(value: number | null | undefined, decimals = 2): string {
  if (value == null || Number.isNaN(value)) return "–";
  return new Intl.NumberFormat(locale(), { maximumFractionDigits: decimals }).format(value);
}

export function pct(value: number | null | undefined, decimals = 1, signed = true): string {
  if (value == null || Number.isNaN(value)) return "–";
  return `${signed ? signedNum(value, decimals) : fixed(Math.abs(value), decimals)} %`;
}

function fixed(value: number, decimals: number): string {
  return new Intl.NumberFormat(locale(), { maximumFractionDigits: decimals, minimumFractionDigits: decimals }).format(value);
}

/** Number with an explicit sign: "+1,5", "−0,3", "±0,0". */
export function signedNum(value: number | null | undefined, decimals = 1): string {
  if (value == null || Number.isNaN(value)) return "–";
  const sign = Number(Math.abs(value).toFixed(decimals)) === 0 ? "±" : value > 0 ? "+" : "−";
  return `${sign}${fixed(Math.abs(value), decimals)}`;
}

export function date(value: string | null | undefined, withTime = false): string {
  if (!value) return "–";
  const d = new Date(value);
  return new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    month: "short",
    year: "numeric",
    ...(withTime ? { hour: "2-digit", minute: "2-digit" } : {}),
  }).format(d);
}

/** "2026-03" -> "mar. 2026" */
export function month(value: string, short = true): string {
  const [y, m] = value.split("-").map(Number);
  return new Intl.DateTimeFormat(locale(), { month: short ? "short" : "long", year: "numeric" }).format(
    new Date(y, m - 1, 1),
  );
}

export function unitSuffix(unitKind: string | null | undefined): string {
  switch (unitKind) {
    case "weight":
      return "/kg";
    case "volume":
      return "/l";
    case "piece":
      return i18n.language === "en" ? "/pc" : "/stk";
    default:
      return "";
  }
}

export function unitPrice(value: number | null | undefined, unitKind: string | null | undefined): string {
  if (value == null) return "–";
  return `${nok(value)}${unitSuffix(unitKind)}`;
}

/** "kg", "liter"/"litre", "stk"/"piece", for headings. */
export function unitWord(unitKind: string | null | undefined): string {
  const en = i18n.language === "en";
  switch (unitKind) {
    case "weight":
      return "kg";
    case "volume":
      return en ? "litre" : "liter";
    default:
      return en ? "piece" : "stk";
  }
}

/** Short day + month for chart axes: "5. okt." / "5 Oct". */
export function shortDate(value: number | string): string {
  return new Intl.DateTimeFormat(locale(), { day: "numeric", month: "short" }).format(new Date(value));
}

/** Local date as YYYY-MM-DD. */
export function isoDate(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}
