import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap, type S } from "../api/client";
import { axisStyle, baseOption, Chart, type Colors } from "../components/Chart";
import { PeriodSelect, periodFrom, type PeriodKey } from "../components/Period";
import { tagPath, useTags } from "../components/TagPicker";
import { Card, CardHeader, PageHeader, Select, Spinner, StatTile } from "../components/ui";
import { month, num, pct, unitPrice } from "../lib/format";

export function InflationPage() {
  const { t } = useTranslation();
  const [period, setPeriod] = useState<PeriodKey>("24m");
  const [tag, setTag] = useState("");
  const tags = useTags();
  const from = periodFrom(period);

  const data = useQuery({
    queryKey: ["stats", "inflation", from, tag],
    queryFn: () => unwrap(api.GET("/api/v1/stats/inflation", { params: { query: { from, tag_id: tag || undefined } } })),
  });

  const index = data.data?.index ?? [];
  const compared = index.reduce((s, p) => s + p.observations, 0);
  const build = useCallback(
    (c: Colors) => ({
      ...baseOption(c),
      grid: { left: 8, right: 16, top: 16, bottom: 4, containLabel: true },
      tooltip: {
        ...(baseOption(c).tooltip as object),
        trigger: "axis",
        axisPointer: { type: "line", lineStyle: { color: c.muted } },
        formatter: (ps: { dataIndex: number }[]) => {
          const p = index[ps[0].dataIndex];
          return `<strong>${month(p.month, false)}</strong><br/>${t("prices.indexValue")}: ${num(p.index, 1)}<br/><span style="color:${c.muted}">${t("prices.observations", { count: p.observations })}</span>`;
        },
      },
      xAxis: { type: "category", data: index.map((p) => month(p.month)), ...axisStyle(c), splitLine: { show: false }, boundaryGap: false },
      yAxis: { type: "value", scale: true, ...axisStyle(c) },
      series: [
        {
          name: t("prices.index"),
          type: "line",
          data: index.map((p) => Math.round(p.index * 10) / 10),
          lineStyle: { width: 2, color: c.series[0] },
          itemStyle: { color: c.series[0], borderColor: c.surface, borderWidth: 2 },
          symbolSize: 8,
          showSymbol: index.length < 30,
          markLine: {
            silent: true,
            symbol: "none",
            label: { show: false },
            lineStyle: { color: c.muted, type: "dashed", width: 1 },
            data: [{ yAxis: 100 }],
          },
        },
      ],
    }),
    [index, t],
  );

  const movers = data.data?.movers ?? [];
  const up = movers.filter((m) => m.change_pct > 0).slice(0, 10);
  const down = [...movers].reverse().filter((m) => m.change_pct < 0).slice(0, 10);

  return (
    <>
      <PageHeader
        title={t("prices.title")}
        subtitle={t("prices.subtitle")}
        actions={
          <>
            <Select className="w-auto max-w-56" value={tag} onChange={(e) => setTag(e.target.value)} aria-label={t("prices.category")}>
              <option value="">{t("prices.allProducts")}</option>
              {(tags.data ?? [])
                .filter((x) => !x.is_attribute)
                .map((x) => ({ id: x.id, path: tagPath(x, tags.data ?? []) }))
                .sort((a, b) => a.path.localeCompare(b.path))
                .map((x) => (
                  <option key={x.id} value={x.id}>
                    {x.path}
                  </option>
                ))}
            </Select>
            <PeriodSelect value={period} onChange={setPeriod} />
          </>
        }
      />
      {data.isLoading ? (
        <Spinner />
      ) : (
        <div className="space-y-5">
          <div className="grid gap-3 sm:grid-cols-3">
            <StatTile
              label={t("prices.change")}
              value={data.data?.change_pct != null ? pct(data.data.change_pct) : "–"}
              sub={index.length > 1 ? `${month(index[0].month)} – ${month(index.at(-1)!.month)}` : undefined}
            />
            <StatTile label={t("prices.compared")} value={num(compared, 0)} sub={t("prices.comparedSub")} />
            <StatTile label={t("prices.tracked")} value={num(movers.length, 0)} sub={t("prices.trackedSub")} />
          </div>

          <Card>
            <CardHeader title={t("prices.indexTitle")} subtitle={t("prices.indexHelp")} />
            <div className="px-2 pb-3 sm:px-4">
              {compared === 0 ? (
                <p className="px-2 py-10 text-center text-sm text-ink-3">{t("prices.notEnough")}</p>
              ) : (
                <Chart build={build} height={280} ariaLabel={t("prices.indexTitle")} />
              )}
            </div>
          </Card>

          <div className="grid gap-5 lg:grid-cols-2">
            <MoverList title={t("prices.risers")} items={up} />
            <MoverList title={t("prices.fallers")} items={down} />
          </div>
        </div>
      )}
    </>
  );
}

function MoverList({ title, items }: { title: string; items: S["PriceMover"][] }) {
  const { t } = useTranslation();
  return (
    <Card>
      <CardHeader title={title} />
      {items.length === 0 ? (
        <p className="p-5 text-sm text-ink-3">{t("common.noData")}</p>
      ) : (
        <ul className="mt-2 divide-y divide-line">
          {items.map((m) => (
            <li key={m.variant_id ?? m.product_id}>
              <Link to="/products/$id" params={{ id: m.product_id }} className="flex items-center gap-3 px-4 py-2.5 hover:bg-surface-0 sm:px-5">
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm font-medium">
                    {m.name} {m.variant_label && m.variant_label !== "løsvekt" && <span className="font-normal text-ink-3">{m.variant_label}</span>}
                  </p>
                  <p className="tabular text-xs text-ink-3">
                    {unitPrice(m.first_price, m.unit_kind)} → {unitPrice(m.last_price, m.unit_kind)}
                  </p>
                </div>
                <span className={`tabular text-sm font-medium ${m.change_pct > 0 ? "text-bad" : "text-good"}`}>{pct(m.change_pct)}</span>
              </Link>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
