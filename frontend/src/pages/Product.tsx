import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { ArrowLeft, Merge, Pencil } from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap, type S } from "../api/client";
import { axisStyle, baseOption, Chart, type Colors } from "../components/Chart";
import { TagPicker } from "../components/TagPicker";
import { Badge, Button, Card, CardHeader, ErrorNote, Field, Input, PageHeader, Select, Spinner, Swatch } from "../components/ui";
import { tagName } from "../i18n";
import { date, nok, num, shortDate, unitPrice, unitWord } from "../lib/format";

export function ProductPage() {
  const { t } = useTranslation();
  const { id } = useParams({ from: "/app/products/$id" });
  const product = useQuery({
    queryKey: ["products", "detail", id],
    queryFn: () => unwrap(api.GET("/api/v1/products/{id}", { params: { path: { id } } })),
  });
  const prices = useQuery({
    queryKey: ["stats", "prices", id],
    queryFn: () => unwrap(api.GET("/api/v1/stats/products/{id}/prices", { params: { path: { id } } })),
  });
  const [editing, setEditing] = useState(false);

  if (product.isLoading) return <Spinner />;
  if (!product.data) return <ErrorNote error={product.error} />;
  const p = product.data;

  return (
    <>
      <Link to="/products" className="mb-3 inline-flex items-center gap-1 text-sm text-ink-2 hover:text-ink">
        <ArrowLeft className="size-4" aria-hidden /> {t("products.title")}
      </Link>
      <PageHeader
        title={p.name}
        subtitle={
          <span className="flex flex-wrap items-center gap-1.5">
            {p.brand && <span className="mr-1">{p.brand}</span>}
            {p.tags.map((tag) => (
              <Link key={tag.id} to="/products" search={{ tag: tag.id }}>
                <Badge>{tagName(tag)}</Badge>
              </Link>
            ))}
          </span>
        }
        actions={
          <Button size="sm" onClick={() => setEditing((e) => !e)}>
            <Pencil className="size-4" aria-hidden /> {t("common.edit")}
          </Button>
        }
      />
      {editing && <ProductEditor product={p} onDone={() => setEditing(false)} />}

      <div className="space-y-5">
        <Card>
          <CardHeader title={t("product.priceHistory")} subtitle={t("product.priceHistorySub", { unit: unitWord(p.unit_kind) })} />
          <div className="px-2 pb-3 sm:px-4">
            {prices.data ? <PriceChart data={prices.data} /> : <Spinner />}
          </div>
        </Card>

        <div className="grid gap-5 lg:grid-cols-2">
          <Card>
            <CardHeader title={t("product.variants")} subtitle={t("product.variantsSub")} />
            <ul className="mt-2 divide-y divide-line text-sm">
              {p.variants.map((v) => (
                <li key={v.id} className="flex justify-between px-4 py-2.5 sm:px-5">
                  <span>{v.label === "løsvekt" ? t("product.loose") : v.label}</span>
                  <span className="text-ink-3">{t("products.timesBought", { count: v.purchase_count })}</span>
                </li>
              ))}
            </ul>
          </Card>
          <Card>
            <CardHeader title={t("product.aliases")} subtitle={t("product.aliasesSub")} />
            <ul className="flex flex-wrap gap-1.5 p-4 sm:px-5">
              {p.aliases.length === 0 && <li className="text-sm text-ink-3">–</li>}
              {p.aliases.map((a) => (
                <li key={a} className="rounded bg-surface-0 px-2 py-0.5 font-mono text-xs">
                  {a}
                </li>
              ))}
            </ul>
          </Card>
        </div>

        <Card>
          <CardHeader title={t("product.purchases")} />
          <div className="overflow-x-auto">
            <table className="mt-2 w-full text-sm">
              <thead className="border-b border-line text-left text-xs text-ink-3">
                <tr>
                  <th className="px-4 py-2 font-medium sm:px-5">{t("receipts.date")}</th>
                  <th className="px-2 py-2 font-medium">{t("receipts.store")}</th>
                  <th className="px-2 py-2 font-medium">{t("product.size")}</th>
                  <th className="px-2 py-2 text-right font-medium">{t("receipt.price")}</th>
                  <th className="px-4 py-2 text-right font-medium sm:px-5">{t("product.unitPrice")}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line">
                {[...(prices.data?.points ?? [])].reverse().map((pt, i) => (
                  <tr key={i}>
                    <td className="px-4 py-2 sm:px-5">
                      <Link to="/receipts/$id" params={{ id: pt.receipt_id }} className="hover:underline">
                        {date(pt.purchased_at)}
                      </Link>
                    </td>
                    <td className="px-2 py-2 text-ink-2">{pt.store_name ?? pt.chain_name ?? "–"}</td>
                    <td className="px-2 py-2 text-ink-2">
                      {pt.quantity_unit !== "pcs" ? `${num(pt.quantity, 3)} ${pt.quantity_unit}` : pt.variant_label === "løsvekt" ? t("product.loose") : (pt.variant_label ?? "–")}
                      {pt.quantity_unit === "pcs" && pt.quantity !== 1 && ` × ${num(pt.quantity)}`}
                    </td>
                    <td className="tabular px-2 py-2 text-right">
                      {nok(pt.total_price)}
                      {pt.discount > 0 && <span className="block text-xs text-good">−{nok(pt.discount)}</span>}
                    </td>
                    <td className="tabular px-4 py-2 text-right sm:px-5">{unitPrice(pt.price_per_unit, p.unit_kind)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      </div>
    </>
  );
}

function PriceChart({ data }: { data: S["ProductPrices"] }) {
  const { t } = useTranslation();
  // One line per chain. Colors follow the chain (sorted by name), not its rank in this chart.
  const chains = useMemo(() => {
    const names = [...new Set(data.points.filter((p) => p.price_per_unit != null).map((p) => p.chain_name ?? t("common.unknownChain")))];
    return names.sort((a, b) => a.localeCompare(b));
  }, [data, t]);

  const build = useCallback(
    (c: Colors) => {
      const colorOf = (i: number) => (i < c.series.length ? c.series[i] : c.other);
      return {
        ...baseOption(c),
        legend:
          chains.length > 1
            ? { top: 0, left: 0, icon: "roundRect", itemWidth: 10, itemHeight: 10, textStyle: { color: c.text2 } }
            : undefined,
        grid: { left: 8, right: 16, top: chains.length > 1 ? 40 : 16, bottom: 4, containLabel: true },
        tooltip: {
          ...(baseOption(c).tooltip as object),
          trigger: "item",
          formatter: (p: { seriesName: string; value: [string, number, string] }) =>
            `<strong>${p.seriesName}</strong><br/>${date(p.value[0])}<br/>${unitPrice(p.value[1], data.unit_kind)}${p.value[2] ? ` · ${p.value[2]}` : ""}`,
        },
        xAxis: {
          type: "time",
          ...axisStyle(c),
          splitNumber: 5,
          splitLine: { show: false },
          axisLabel: { color: c.muted, fontSize: 12, hideOverlap: true, formatter: (v: number) => shortDate(v) },
        },
        yAxis: {
          type: "value",
          scale: true,
          ...axisStyle(c),
          axisLabel: { color: c.muted, fontSize: 12, formatter: (v: number) => nok(v, 0) },
        },
        series: chains.map((chain, i) => ({
          name: chain,
          type: "line",
          step: false,
          showSymbol: true,
          symbolSize: 8,
          lineStyle: { width: 2, color: colorOf(i) },
          itemStyle: { color: colorOf(i), borderColor: c.surface, borderWidth: 2 },
          data: data.points
            .filter((p) => p.price_per_unit != null && (p.chain_name ?? t("common.unknownChain")) === chain)
            .map((p) => [p.purchased_at, p.price_per_unit, p.variant_label === "løsvekt" ? "" : (p.variant_label ?? "")]),
        })),
      };
    },
    [chains, data, t],
  );

  if (!data.points.some((p) => p.price_per_unit != null)) {
    return <p className="px-2 py-8 text-center text-sm text-ink-3">{t("product.noPrices")}</p>;
  }
  return (
    <>
      <Chart build={build} height={280} ariaLabel={t("product.priceHistory")} />
      {chains.length === 1 && (
        <p className="mt-1 flex items-center gap-2 px-2 text-xs text-ink-3">
          <Swatch color="var(--series-1)" /> {chains[0]}
        </p>
      )}
    </>
  );
}

function ProductEditor({ product, onDone }: { product: S["ProductDetail"]; onDone: () => void }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [name, setName] = useState(product.name);
  const [brand, setBrand] = useState(product.brand ?? "");
  const [kind, setKind] = useState(product.unit_kind as S["UnitKind"]);
  const [tagIds, setTagIds] = useState(product.tags.map((x) => x.id));
  const [mergeQuery, setMergeQuery] = useState("");
  const candidates = useQuery({
    queryKey: ["products", "search", mergeQuery],
    queryFn: () => unwrap(api.GET("/api/v1/products", { params: { query: { q: mergeQuery, limit: 6 } } })),
    enabled: mergeQuery.trim().length >= 2,
  });

  const invalidate = () => {
    qc.invalidateQueries({ queryKey: ["products"] });
    qc.invalidateQueries({ queryKey: ["stats"] });
    qc.invalidateQueries({ queryKey: ["tags"] });
  };
  const save = useMutation({
    mutationFn: () =>
      unwrap(
        api.PATCH("/api/v1/products/{id}", {
          params: { path: { id: product.id } },
          body: { name, brand, unit_kind: kind !== product.unit_kind ? kind : undefined, tag_ids: tagIds },
        }),
      ),
    onSuccess: () => {
      invalidate();
      onDone();
    },
  });
  const merge = useMutation({
    mutationFn: (into: string) =>
      unwrap(api.POST("/api/v1/products/{id}/merge", { params: { path: { id: product.id } }, body: { into_id: into } })),
    onSuccess: (res) => {
      invalidate();
      navigate({ to: "/products/$id", params: { id: res.id } });
    },
  });

  return (
    <Card className="mb-5 space-y-4 p-4 sm:p-5">
      <div className="grid gap-3 sm:grid-cols-3">
        <Field label={t("product.name")}>
          <Input value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label={t("product.brand")}>
          <Input value={brand} onChange={(e) => setBrand(e.target.value)} />
        </Field>
        <Field label={t("product.unitKind")} hint={t("product.unitKindHint")}>
          <Select value={kind} onChange={(e) => setKind(e.target.value as S["UnitKind"])}>
            <option value="weight">{t("unitKind.weight")}</option>
            <option value="volume">{t("unitKind.volume")}</option>
            <option value="piece">{t("unitKind.piece")}</option>
          </Select>
        </Field>
      </div>
      <Field label={t("product.tags")}>
        <TagPicker value={tagIds} onChange={setTagIds} />
      </Field>
      <ErrorNote error={save.error} />
      <div className="flex gap-2">
        <Button variant="primary" onClick={() => save.mutate()} loading={save.isPending}>
          {t("common.save")}
        </Button>
        <Button variant="ghost" onClick={onDone}>
          {t("common.cancel")}
        </Button>
      </div>

      <div className="border-t border-line pt-4">
        <p className="flex items-center gap-2 text-sm font-medium">
          <Merge className="size-4" aria-hidden /> {t("product.mergeTitle")}
        </p>
        <p className="mt-1 text-sm text-ink-3">{t("product.mergeHelp")}</p>
        <Input className="mt-2" value={mergeQuery} onChange={(e) => setMergeQuery(e.target.value)} placeholder={t("review.searchProduct")} />
        <div className="mt-2 flex flex-wrap gap-2">
          {candidates.data?.items
            .filter((c) => c.id !== product.id)
            .map((c) => (
              <Button
                key={c.id}
                size="sm"
                onClick={() => confirm(t("product.confirmMerge", { from: product.name, into: c.name })) && merge.mutate(c.id)}
                loading={merge.isPending}
              >
                {c.name}
              </Button>
            ))}
        </div>
        <ErrorNote error={merge.error} />
      </div>
    </Card>
  );
}
