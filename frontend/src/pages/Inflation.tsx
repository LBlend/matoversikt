import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap, type S } from "../api/client";
import { axisStyle, baseOption, Chart, type Colors } from "../components/Chart";
import { PeriodSelect, periodFrom, type PeriodKey } from "../components/Period";
import { tagPath, useTags } from "../components/TagPicker";
import { Card, CardHeader, PageHeader, Select, Spinner, StatTile } from "../components/ui";
import { tagName } from "../i18n";
import { month, num, pct, signedNum, unitPrice } from "../lib/format";

/** Fewer compared purchases than this and a category's figure is marked as uncertain. */
const FEW_OBSERVATIONS = 5;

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
  const official = data.data?.official ?? null;
  const officialLabel = official ? tagName({ name_nb: official.label_nb, name_en: official.label_en }) : "";
  const compared = index.reduce((s, p) => s + p.observations, 0);
  const build = useCallback(
    (c: Colors) => {
      const ssbName = t("prices.ssbSeries", { label: officialLabel });
      return {
        ...baseOption(c),
        legend: official
          ? { top: 0, left: 0, icon: "roundRect", itemWidth: 10, itemHeight: 10, textStyle: { color: c.text2 } }
          : undefined,
        grid: { left: 8, right: 16, top: official ? 40 : 16, bottom: 4, containLabel: true },
        tooltip: {
          ...(baseOption(c).tooltip as object),
          trigger: "axis",
          axisPointer: { type: "line", lineStyle: { color: c.muted } },
          formatter: (ps: { dataIndex: number }[]) => {
            const i = ps[0].dataIndex;
            const p = index[i];
            const o = official?.points[i]?.index;
            const dot = (color: string) =>
              `<span style="display:inline-block;width:8px;height:8px;border-radius:2px;margin-right:6px;background:${color}"></span>`;
            return [
              `<strong>${month(p.month, false)}</strong>`,
              `${dot(c.series[0])}${t("prices.you")}: ${num(p.index, 1)}`,
              official ? `${dot(c.series[1])}${ssbName}: ${o != null ? num(o, 1) : "–"}` : "",
              `<span style="color:${c.muted}">${t("prices.observations", { count: p.observations })}</span>`,
            ]
              .filter(Boolean)
              .join("<br/>");
          },
        },
        xAxis: { type: "category", data: index.map((p) => month(p.month)), ...axisStyle(c), splitLine: { show: false }, boundaryGap: false },
        yAxis: { type: "value", scale: true, ...axisStyle(c) },
        series: [
          {
            name: t("prices.you"),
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
          ...(official
            ? [
                {
                  name: ssbName,
                  type: "line",
                  data: official.points.map((p) => (p.index != null ? Math.round(p.index * 10) / 10 : null)),
                  lineStyle: { width: 2, color: c.series[1] },
                  itemStyle: { color: c.series[1], borderColor: c.surface, borderWidth: 2 },
                  symbolSize: 8,
                  showSymbol: index.length < 30,
                },
              ]
            : []),
        ],
      };
    },
    [index, official, officialLabel, t],
  );

  const movers = data.data?.movers ?? [];
  const up = movers.filter((m) => m.change_pct > 0).slice(0, 10);
  const down = [...movers].reverse().filter((m) => m.change_pct < 0).slice(0, 10);
  const ssbChange = official?.change;
  const lastMonth = index.at(-1)?.month;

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
          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <StatTile
              label={t("prices.change")}
              value={data.data?.change_pct != null ? pct(data.data.change_pct) : "–"}
              sub={index.length > 1 ? `${month(index[0].month)} – ${month(index.at(-1)!.month)}` : undefined}
            />
            <StatTile
              label={t("prices.ssbTile")}
              value={ssbChange ? pct(ssbChange.official_pct) : "–"}
              sub={
                ssbChange
                  ? t("prices.ssbTileSub", { from: month(ssbChange.from_month), to: month(ssbChange.to_month), you: pct(ssbChange.personal_pct) })
                  : officialLabel || undefined
              }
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
                <Chart build={build} height={300} ariaLabel={t("prices.indexTitle")} />
              )}
            </div>
            {compared > 0 && (
              <p className="border-t border-line px-4 py-2.5 text-xs text-ink-3 sm:px-5">
                {official
                  ? [
                      official.latest_month && lastMonth && official.latest_month < lastMonth
                        ? t("prices.ssbLatest", { month: month(official.latest_month, false) })
                        : "",
                      t("prices.ssbSource"),
                    ]
                      .filter(Boolean)
                      .join(" ")
                  : t("prices.ssbMissing")}
              </p>
            )}
          </Card>

          <CategoryTable from={from} tags={tags.data ?? []} />

          <div className="grid gap-5 lg:grid-cols-2">
            <MoverList title={t("prices.risers")} items={up} />
            <MoverList title={t("prices.fallers")} items={down} />
          </div>
        </div>
      )}
    </>
  );
}

function CategoryTable({ from, tags }: { from: string | undefined; tags: S["Tag"][] }) {
  const { t } = useTranslation();
  const data = useQuery({
    queryKey: ["stats", "inflation", "categories", from],
    queryFn: () => unwrap(api.GET("/api/v1/stats/inflation/categories", { params: { query: { from } } })),
  });
  if (!data.data?.latest_official_month) return null;
  const rows = data.data.categories;

  return (
    <Card>
      <CardHeader title={t("prices.byCategoryTitle")} subtitle={t("prices.byCategoryHelp")} />
      {rows.length === 0 ? (
        <p className="p-5 text-sm text-ink-3">{t("prices.byCategoryEmpty")}</p>
      ) : (
        <div className="mt-2 overflow-x-auto">
          <table className="w-full text-sm">
            <thead className="border-y border-line text-left text-xs text-ink-3">
              <tr>
                <th className="px-4 py-2.5 font-medium sm:px-5">{t("prices.colCategory")}</th>
                <th className="px-2 py-2.5 text-right font-medium">{t("prices.colYou")}</th>
                <th className="px-2 py-2.5 text-right font-medium">{t("prices.colSsb")}</th>
                <th className="px-4 py-2.5 text-right font-medium sm:px-5">{t("prices.colDiff")}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line">
              {rows.map((r) => {
                const tag = tags.find((x) => x.id === r.tag_id);
                const few = r.observations < FEW_OBSERVATIONS;
                return (
                  <tr key={r.tag_id}>
                    <td className="px-4 py-2.5 sm:px-5">
                      {tag ? tagPath(tag, tags) : tagName(r)}
                      <span className="hidden text-xs text-ink-3 sm:block">
                        {month(r.change.from_month)} – {month(r.change.to_month)} · {t("prices.observations", { count: r.observations })}
                        {few && <span title={t("prices.fewData")}> · {t("prices.fewData")}</span>}
                      </span>
                    </td>
                    <td className="tabular px-2 py-2.5 text-right whitespace-nowrap">{pct(r.change.personal_pct)}</td>
                    <td className="tabular px-2 py-2.5 text-right whitespace-nowrap">
                      {pct(r.change.official_pct)}
                      <span className="hidden text-xs whitespace-normal text-ink-3 sm:block">
                        {tagName({ name_nb: r.ssb_label_nb, name_en: r.ssb_label_en })}
                      </span>
                    </td>
                    <td className={`tabular px-4 py-2.5 text-right font-medium whitespace-nowrap sm:px-5 ${few ? "text-ink-3" : ""}`}>
                      {t("prices.pp", { value: signedNum(r.change.personal_pct - r.change.official_pct) })}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <p className="border-t border-line px-4 py-2.5 text-xs text-ink-3 sm:px-5">{t("prices.ssbSource")}</p>
    </Card>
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
