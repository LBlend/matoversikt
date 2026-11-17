import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { ClipboardCheck, Receipt as ReceiptIcon } from "lucide-react";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap } from "../api/client";
import { BarList } from "../components/BarList";
import { Chart } from "../components/Chart";
import { monthlyBars } from "../components/charts";
import { Card, CardHeader, Empty, PageHeader, Spinner, StatTile } from "../components/ui";
import { tagName } from "../i18n";
import { date, isoDate, nok, pct } from "../lib/format";
import { ReceiptStatusBadge } from "./Receipts";

export function DashboardPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const now = new Date();
  const monthStart = isoDate(new Date(now.getFullYear(), now.getMonth(), 1));
  const yearAgo = isoDate(new Date(now.getFullYear() - 1, now.getMonth() + 1, 1));

  const month = useQuery({
    queryKey: ["stats", "summary", monthStart],
    queryFn: () => unwrap(api.GET("/api/v1/stats/summary", { params: { query: { from: monthStart } } })),
  });
  const monthly = useQuery({
    queryKey: ["stats", "spending", "none"],
    queryFn: () => unwrap(api.GET("/api/v1/stats/spending", { params: { query: { group_by: "none" } } })),
  });
  const chains = useQuery({
    queryKey: ["stats", "spending", "chain"],
    queryFn: () => unwrap(api.GET("/api/v1/stats/spending", { params: { query: { group_by: "chain" } } })),
  });
  const categories = useQuery({
    queryKey: ["stats", "categories", null, yearAgo],
    queryFn: () => unwrap(api.GET("/api/v1/stats/categories", { params: { query: { from: yearAgo } } })),
  });
  const inflation = useQuery({
    queryKey: ["stats", "inflation", "12m"],
    queryFn: () => unwrap(api.GET("/api/v1/stats/inflation", { params: { query: { from: yearAgo } } })),
  });
  const recent = useQuery({
    queryKey: ["receipts", "recent"],
    queryFn: () => unwrap(api.GET("/api/v1/receipts", { params: { query: { limit: 6 } } })),
  });

  const total = monthly.data?.series[0];
  const build = useMemo(
    () => monthlyBars(monthly.data?.months ?? [], total ? [{ name: t("dashboard.spent"), values: total.values }] : [], t("common.other")),
    [monthly.data, total, t],
  );

  const isEmpty = recent.data && recent.data.total === 0;

  return (
    <>
      <PageHeader title={t("dashboard.title")} subtitle={t("dashboard.subtitle")} />

      {month.data && month.data.open_reviews > 0 && (
        <Link
          to="/review"
          className="mb-5 flex items-center gap-3 rounded-xl border border-[color-mix(in_srgb,var(--accent)_40%,transparent)] bg-surface-1 px-4 py-3 text-sm hover:bg-surface-0"
        >
          <ClipboardCheck className="size-5 text-accent" aria-hidden />
          <span className="flex-1">{t("dashboard.reviewBanner", { count: month.data.open_reviews })}</span>
          <span className="font-medium text-accent">{t("dashboard.reviewNow")}</span>
        </Link>
      )}

      {isEmpty ? (
        <Card>
          <Empty icon={<ReceiptIcon className="size-10" />} title={t("dashboard.emptyTitle")}>
            {t("dashboard.emptyBody")}
          </Empty>
        </Card>
      ) : (
        <div className="space-y-5">
          <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            <StatTile
              label={t("dashboard.thisMonth")}
              value={nok(month.data?.total_spent, 0)}
              sub={t("dashboard.receiptsCount", { count: month.data?.receipt_count ?? 0 })}
            />
            <StatTile label={t("dashboard.avgReceipt")} value={nok(month.data?.average_receipt, 0)} />
            <StatTile label={t("dashboard.saved")} value={nok(month.data?.total_saved, 0)} sub={t("dashboard.savedSub")} />
            <StatTile
              label={t("dashboard.inflation")}
              value={inflation.data?.change_pct != null ? pct(inflation.data.change_pct) : "–"}
              sub={t("dashboard.inflationSub")}
            />
          </div>

          <Card>
            <CardHeader title={t("dashboard.perMonth")} subtitle={t("dashboard.last12")} />
            <div className="px-2 pb-3 sm:px-4">
              {monthly.isLoading ? <Spinner /> : <Chart build={build} height={260} ariaLabel={t("dashboard.perMonth")} />}
            </div>
          </Card>

          <div className="grid gap-5 lg:grid-cols-2">
            <Card>
              <CardHeader title={t("dashboard.byChain")} subtitle={t("dashboard.last12")} />
              <div className="p-4 sm:p-5">
                {chains.data && chains.data.series.length > 0 ? (
                  <BarList
                    format={(v) => nok(v, 0)}
                    items={chains.data.series.slice(0, 8).map((s) => ({
                      key: s.id ?? "unknown",
                      label: s.name || t("common.unknownChain"),
                      value: s.total,
                    }))}
                  />
                ) : (
                  <p className="text-sm text-ink-3">{t("common.noData")}</p>
                )}
              </div>
            </Card>
            <Card>
              <CardHeader
                title={t("dashboard.byCategory")}
                subtitle={t("dashboard.last12")}
                actions={
                  <Link to="/spending" className="text-sm text-accent hover:underline">
                    {t("common.more")}
                  </Link>
                }
              />
              <div className="p-4 sm:p-5">
                {categories.data && categories.data.categories.length > 0 ? (
                  <BarList
                    format={(v) => nok(v, 0)}
                    items={categories.data.categories.slice(0, 8).map((c) => ({
                      key: c.tag_id,
                      label: tagName(c),
                      value: c.total,
                      onClick: () => navigate({ to: "/products", search: { tag: c.tag_id } }),
                    }))}
                  />
                ) : (
                  <p className="text-sm text-ink-3">{t("common.noData")}</p>
                )}
              </div>
            </Card>
          </div>

          <Card>
            <CardHeader
              title={t("dashboard.recent")}
              actions={
                <Link to="/receipts" className="text-sm text-accent hover:underline">
                  {t("common.seeAll")}
                </Link>
              }
            />
            <ul className="mt-2 divide-y divide-line">
              {recent.data?.items.map((r) => (
                <li key={r.id}>
                  <Link
                    to="/receipts/$id"
                    params={{ id: r.id }}
                    className="flex items-center gap-3 px-4 py-3 hover:bg-surface-0 sm:px-5"
                  >
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-sm font-medium">{r.store_name ?? t("common.unknownStore")}</p>
                      <p className="text-xs text-ink-3">{date(r.purchased_at ?? r.created_at)}</p>
                    </div>
                    <ReceiptStatusBadge status={r.status} reviewCount={r.review_count} />
                    <span className="tabular w-24 text-right text-sm">{nok(r.total)}</span>
                  </Link>
                </li>
              ))}
            </ul>
          </Card>
        </div>
      )}
    </>
  );
}
