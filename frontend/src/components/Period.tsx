import { useTranslation } from "react-i18next";
import { isoDate } from "../lib/format";
import { Select } from "./ui";

export type PeriodKey = "3m" | "6m" | "12m" | "24m" | "all";

/** First day of the period as YYYY-MM-DD (start of month), or undefined for "all". */
export function periodFrom(p: PeriodKey): string | undefined {
  const now = new Date();
  const months = { "3m": 2, "6m": 5, "12m": 11, "24m": 23, all: null }[p];
  if (months == null) return "2000-01-01";
  return isoDate(new Date(now.getFullYear(), now.getMonth() - months, 1));
}

export function PeriodSelect({ value, onChange }: { value: PeriodKey; onChange: (p: PeriodKey) => void }) {
  const { t } = useTranslation();
  return (
    <Select className="w-auto" value={value} onChange={(e) => onChange(e.target.value as PeriodKey)} aria-label={t("period.label")}>
      {(["3m", "6m", "12m", "24m", "all"] as const).map((p) => (
        <option key={p} value={p}>
          {t(`period.${p}`)}
        </option>
      ))}
    </Select>
  );
}
