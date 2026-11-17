import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { ArrowLeftRight, Info } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap } from "../api/client";
import { axisStyle, baseOption, Chart, type Colors } from "../components/Chart";
import { PeriodSelect, periodFrom, type PeriodKey } from "../components/Period";
import { Button, Card, CardHeader, Empty, PageHeader, Select, Spinner } from "../components/ui";
import { pct, unitPrice } from "../lib/format";

/** Below this many products in common, the result is shown as uncertain. */
const MIN_ITEMS = 10;

export function ComparePage() {
  const { t } = useTranslation();
  const [period, setPeriod] = useState<PeriodKey>("6m");
  const [a, setA] = useState("");
  const [b, setB] = useState("");
  const from = periodFrom(period);

  const chains = useQuery({ queryKey: ["chains"], queryFn: () => unwrap(api.GET("/api/v1/chains")) });
  const usage = useQuery({
    queryKey: ["stats", "spending", "chain", "all"],
    queryFn: () => unwrap(api.GET("/api/v1/stats/spending", { params: { query: { group_by: "chain", from: "2000-01-01" } } })),
  });

  // Default: the two chains the user spends most at.
  useEffect(() => {
    if (a || !usage.data) return;
    const used = usage.data.series.filter((s) => s.id).map((s) => s.id!);
    if (used.length >= 2) {
      setA(used[0]);
      setB(used[1]);
    }
  }, [usage.data, a]);

  const result = useQuery({
    queryKey: ["stats", "compare", a, b, from],
    queryFn: () => unwrap(api.GET("/api/v1/stats/compare", { params: { query: { chain_a: a, chain_b: b, from } } })),
    enabled: !!a && !!b && a !== b,
  });

  const items = result.data?.items ?? [];
  const sorted = [...items].sort((x, y) => x.diff_pct - y.diff_pct);
  const build = useCallback(
    (c: Colors) => ({
      ...baseOption(c),
      grid: { left: 8, right: 24, top: 8, bottom: 4, containLabel: true },
      tooltip: {
        ...(baseOption(c).tooltip as object),
        trigger: "item",
        formatter: (p: { dataIndex: number }) => {
          const it = sorted[p.dataIndex];
          return `<strong>${it.name}</strong> ${it.variant_label ?? ""}<br/>${result.data?.chain_a}: ${unitPrice(it.price_a, it.unit_kind)}<br/>${result.data?.chain_b}: ${unitPrice(it.price_b, it.unit_kind)}<br/>${pct(it.diff_pct)}`;
        },
      },
      xAxis: { type: "value", ...axisStyle(c), axisLabel: { color: c.muted, fontSize: 12, formatter: (v: number) => `${v} %` } },
      yAxis: {
        type: "category",
        data: sorted.map((i) => `${i.name}${i.variant_label && i.variant_label !== "løsvekt" ? ` ${i.variant_label}` : ""}`),
        ...axisStyle(c),
        splitLine: { show: false },
        axisLabel: { color: c.text2, fontSize: 12, width: 160, overflow: "truncate" },
      },
      series: [
        {
          type: "bar",
          barMaxWidth: 18,
          data: sorted.map((i) => ({
            value: Math.round(i.diff_pct * 10) / 10,
            // Diverging: cheaper at B (cool) vs more expensive at B (warm).
            itemStyle: { color: i.diff_pct < 0 ? c.neg : c.pos, borderRadius: i.diff_pct < 0 ? [4, 0, 0, 4] : [0, 4, 4, 0] },
          })),
        },
      ],
    }),
    [sorted, result.data],
  );

  const options = (chains.data ?? []).map((c) => (
    <option key={c.id} value={c.id}>
      {c.name}
    </option>
  ));
  const diff = result.data?.basket_diff_pct;

  return (
    <>
      <PageHeader title={t("compare.title")} subtitle={t("compare.subtitle")} actions={<PeriodSelect value={period} onChange={setPeriod} />} />
      <Card className="mb-5 flex flex-wrap items-center gap-2 p-4">
        <Select className="w-auto min-w-40 flex-1" value={a} onChange={(e) => setA(e.target.value)} aria-label={t("compare.chainA")}>
          <option value="">{t("compare.pick")}</option>
          {options}
        </Select>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            setA(b);
            setB(a);
          }}
          aria-label={t("compare.swap")}
        >
          <ArrowLeftRight className="size-4" />
        </Button>
        <Select className="w-auto min-w-40 flex-1" value={b} onChange={(e) => setB(e.target.value)} aria-label={t("compare.chainB")}>
          <option value="">{t("compare.pick")}</option>
          {options}
        </Select>
      </Card>

      {!a || !b || a === b ? (
        <Card>
          <Empty title={t("compare.pickTwo")} />
        </Card>
      ) : result.isLoading ? (
        <Spinner />
      ) : result.data && items.length === 0 ? (
        <Card>
          <Empty title={t("compare.noOverlap")}>{t("compare.noOverlapBody")}</Empty>
        </Card>
      ) : result.data ? (
        <div className="space-y-5">
          <Card className="p-5">
            <p className="text-sm text-ink-2">{t("compare.basket")}</p>
            <p className="mt-1 text-2xl font-semibold tracking-tight">
              {diff == null || Math.abs(diff) < 0.5
                ? t("compare.same", { a: result.data.chain_a, b: result.data.chain_b })
                : diff < 0
                  ? t("compare.cheaper", { b: result.data.chain_b, a: result.data.chain_a, pct: pct(Math.abs(diff), 1, false) })
                  : t("compare.pricier", { b: result.data.chain_b, a: result.data.chain_a, pct: pct(diff, 1, false) })}
            </p>
            <p className="mt-1 text-sm text-ink-3">
              {t("compare.basis", { count: items.length, onlyA: result.data.only_a, onlyB: result.data.only_b, a: result.data.chain_a, b: result.data.chain_b })}
            </p>
            {items.length < MIN_ITEMS && (
              <p className="mt-3 flex items-start gap-2 text-sm text-ink-2">
                <Info className="mt-0.5 size-4 shrink-0" aria-hidden /> {t("compare.fewItems", { min: MIN_ITEMS })}
              </p>
            )}
          </Card>

          <Card>
            <CardHeader title={t("compare.perProduct")} subtitle={t("compare.perProductHelp", { a: result.data.chain_a, b: result.data.chain_b })} />
            <div className="px-2 pb-3 sm:px-4">
              <Chart build={build} height={Math.max(160, sorted.length * 30 + 40)} ariaLabel={t("compare.perProduct")} />
            </div>
          </Card>

          <Card>
            <div className="overflow-x-auto">
              <table className="w-full text-sm">
                <thead className="border-b border-line text-left text-xs text-ink-3">
                  <tr>
                    <th className="px-4 py-2.5 font-medium sm:px-5">{t("compare.product")}</th>
                    <th className="px-2 py-2.5 text-right font-medium">{result.data.chain_a}</th>
                    <th className="px-2 py-2.5 text-right font-medium">{result.data.chain_b}</th>
                    <th className="px-4 py-2.5 text-right font-medium sm:px-5">{t("compare.diff")}</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line">
                  {items.map((i) => (
                    <tr key={`${i.product_id}-${i.variant_id}`}>
                      <td className="px-4 py-2.5 sm:px-5">
                        <Link to="/products/$id" params={{ id: i.product_id }} className="hover:underline">
                          {i.name}
                        </Link>{" "}
                        {i.variant_label && i.variant_label !== "løsvekt" && <span className="text-ink-3">{i.variant_label}</span>}
                      </td>
                      <td className="tabular px-2 py-2.5 text-right">
                        {unitPrice(i.price_a, i.unit_kind)}
                        <span className="block text-xs text-ink-3">{t("compare.n", { count: i.purchases_a })}</span>
                      </td>
                      <td className="tabular px-2 py-2.5 text-right">
                        {unitPrice(i.price_b, i.unit_kind)}
                        <span className="block text-xs text-ink-3">{t("compare.n", { count: i.purchases_b })}</span>
                      </td>
                      <td className="tabular px-4 py-2.5 text-right font-medium sm:px-5">
                        {pct(i.diff_pct)}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Card>
        </div>
      ) : null}
    </>
  );
}
