import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { ChevronRight } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap } from "../api/client";
import { BarList } from "../components/BarList";
import { Chart, chartColors } from "../components/Chart";
import { foldSeries, MAX_SERIES, monthlyBars } from "../components/charts";
import { PeriodSelect, periodFrom, type PeriodKey } from "../components/Period";
import { Card, CardHeader, PageHeader, Segmented, Spinner } from "../components/ui";
import { tagName } from "../i18n";
import { nok } from "../lib/format";
import { useTheme } from "../theme";

type GroupBy = "chain" | "group" | "store" | "category";

export function SpendingPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { resolved } = useTheme();
  const [groupBy, setGroupBy] = useState<GroupBy>("chain");
  const [period, setPeriod] = useState<PeriodKey>("12m");
  const [path, setPath] = useState<{ id: string; name: string }[]>([]);
  const from = periodFrom(period);
  const parent = path.at(-1)?.id;

  const spending = useQuery({
    queryKey: ["stats", "spending", groupBy, from],
    queryFn: () => unwrap(api.GET("/api/v1/stats/spending", { params: { query: { group_by: groupBy, from } } })),
  });
  const categories = useQuery({
    queryKey: ["stats", "categories", parent ?? null, from],
    queryFn: () => unwrap(api.GET("/api/v1/stats/categories", { params: { query: { parent_id: parent, from } } })),
  });

  const unknown = groupBy === "category" ? t("common.uncategorized") : groupBy === "store" ? t("common.unknownStore") : t("common.unknownChain");
  const series = useMemo(
    () =>
      (spending.data?.series ?? []).map((s) => ({
        name: s.id || s.name ? (groupBy === "category" ? tagName({ name_nb: s.name, name_en: s.name_en }) : s.name) : unknown,
        values: s.values,
        total: s.total,
      })),
    [spending.data, groupBy, unknown],
  );
  const folded = useMemo(() => foldSeries(series, t("common.other")), [series, t]);
  const build = useMemo(() => monthlyBars(spending.data?.months ?? [], folded, t("common.other")), [spending.data, folded, t]);
  const total = series.reduce((s, x) => s + x.total, 0);
  // Swatch colors for the totals list = the same slots the chart uses (theme dependent).
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const colors = useMemo(() => chartColors(), [resolved]);

  return (
    <>
      <PageHeader title={t("spending.title")} subtitle={t("spending.subtitle")} actions={<PeriodSelect value={period} onChange={setPeriod} />} />
      <div className="space-y-5">
        <Card>
          <CardHeader
            title={t("spending.perMonth")}
            subtitle={t("spending.total", { total: nok(total, 0) })}
            actions={
              <Segmented
                label={t("spending.groupBy")}
                value={groupBy}
                onChange={setGroupBy}
                options={[
                  { value: "chain", label: t("spending.chain") },
                  { value: "group", label: t("spending.group") },
                  { value: "store", label: t("spending.store") },
                  { value: "category", label: t("spending.category") },
                ]}
              />
            }
          />
          <div className="px-2 pb-3 sm:px-4">
            {spending.isLoading ? <Spinner /> : <Chart build={build} height={320} ariaLabel={t("spending.perMonth")} />}
          </div>
          <div className="border-t border-line p-4 sm:p-5">
            <BarList
              format={(v) => nok(v, 0)}
              items={series.map((s, i) => ({
                key: s.name + i,
                label: s.name,
                value: s.total,
                color: i < MAX_SERIES ? colors.series[i] : colors.other,
              }))}
            />
          </div>
        </Card>

        <Card>
          <CardHeader
            title={t("spending.categories")}
            subtitle={
              <span className="flex flex-wrap items-center gap-1">
                <button className="hover:underline" onClick={() => setPath([])}>
                  {t("spending.allCategories")}
                </button>
                {path.map((p, i) => (
                  <span key={p.id} className="flex items-center gap-1">
                    <ChevronRight className="size-3" aria-hidden />
                    <button className="hover:underline" onClick={() => setPath(path.slice(0, i + 1))}>
                      {p.name}
                    </button>
                  </span>
                ))}
              </span>
            }
          />
          <div className="p-4 sm:p-5">
            {categories.isLoading ? (
              <Spinner />
            ) : categories.data && categories.data.categories.length > 0 ? (
              <>
                <BarList
                  format={(v) => nok(v, 0)}
                  items={[
                    ...categories.data.categories.map((c) => ({
                      key: c.tag_id,
                      label: tagName(c),
                      value: c.total,
                      extra: c.has_children ? <ChevronRight className="size-3.5 text-ink-3" aria-hidden /> : undefined,
                      onClick: c.has_children
                        ? () => setPath([...path, { id: c.tag_id, name: tagName(c) }])
                        : () => navigate({ to: "/products", search: { tag: c.tag_id } }),
                    })),
                    ...(categories.data.other > 0.5
                      ? [{ key: "other", label: parent ? t("spending.otherInCategory") : t("common.uncategorized"), value: categories.data.other }]
                      : []),
                  ]}
                />
                <p className="mt-4 text-xs text-ink-3">{t("spending.splitNote")}</p>
              </>
            ) : (
              <p className="text-sm text-ink-3">{t("common.noData")}</p>
            )}
          </div>
        </Card>
      </div>
    </>
  );
}
