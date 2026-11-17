import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { Loader2, Receipt as ReceiptIcon } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap } from "../api/client";
import { Badge, Button, Card, Empty, PageHeader, Segmented, Spinner } from "../components/ui";
import { date, nok } from "../lib/format";

const PAGE = 50;

export function ReceiptStatusBadge({ status, reviewCount = 0 }: { status: string; reviewCount?: number }) {
  const { t } = useTranslation();
  switch (status) {
    case "pending":
    case "processing":
      return (
        <Badge tone="info">
          <Loader2 className="size-3 animate-spin" aria-hidden />
          {t(`status.${status}`)}
        </Badge>
      );
    case "needs_review":
      return <Badge tone="warn">{reviewCount > 0 ? t("status.reviewCount", { count: reviewCount }) : t("status.needs_review")}</Badge>;
    case "failed":
      return <Badge tone="bad">{t("status.failed")}</Badge>;
    default:
      return <Badge tone="good">{t("status.done")}</Badge>;
  }
}

export function ReceiptsPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const search = useSearch({ from: "/app/receipts" });
  const status = search.status ?? "all";
  const [page, setPage] = useState(0);

  const receipts = useQuery({
    queryKey: ["receipts", status, page],
    queryFn: () =>
      unwrap(
        api.GET("/api/v1/receipts", {
          params: { query: { status: status === "all" ? undefined : status, limit: PAGE, offset: page * PAGE } },
        }),
      ),
    // Poll while something is being processed.
    refetchInterval: (q) =>
      q.state.data?.items.some((r) => r.status === "pending" || r.status === "processing") ? 3000 : false,
  });

  return (
    <>
      <PageHeader title={t("receipts.title")} subtitle={t("receipts.subtitle", { count: receipts.data?.total ?? 0 })} />
      <div className="mb-4 overflow-x-auto">
        <Segmented
          label={t("receipts.filter")}
          value={status}
          onChange={(v) => {
            setPage(0);
            navigate({ to: "/receipts", search: { status: v === "all" ? undefined : v } });
          }}
          options={[
            { value: "all", label: t("receipts.all") },
            { value: "needs_review", label: t("status.needs_review") },
            { value: "processing", label: t("status.processing") },
            { value: "failed", label: t("status.failed") },
          ]}
        />
      </div>
      <Card>
        {receipts.isLoading ? (
          <Spinner />
        ) : !receipts.data?.items.length ? (
          <Empty icon={<ReceiptIcon className="size-10" />} title={t("receipts.empty")}>
            {t("dashboard.emptyBody")}
          </Empty>
        ) : (
          <table className="w-full text-sm">
            <thead className="border-b border-line text-left text-xs text-ink-3">
              <tr>
                <th className="px-4 py-2.5 font-medium sm:px-5">{t("receipts.store")}</th>
                <th className="hidden px-2 py-2.5 font-medium sm:table-cell">{t("receipts.date")}</th>
                <th className="hidden px-2 py-2.5 font-medium md:table-cell">{t("receipts.items")}</th>
                <th className="px-2 py-2.5 font-medium">{t("receipts.status")}</th>
                <th className="px-4 py-2.5 text-right font-medium sm:px-5">{t("receipts.total")}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line">
              {receipts.data.items.map((r) => (
                <tr key={r.id} className="cursor-pointer hover:bg-surface-0" onClick={() => navigate({ to: "/receipts/$id", params: { id: r.id } })}>
                  <td className="px-4 py-3 sm:px-5">
                    <Link to="/receipts/$id" params={{ id: r.id }} className="font-medium hover:underline" onClick={(e) => e.stopPropagation()}>
                      {r.store_name ?? t("common.unknownStore")}
                    </Link>
                    <p className="text-xs text-ink-3 sm:hidden">{date(r.purchased_at ?? r.created_at)}</p>
                    {r.chain_name && r.store_name && !r.store_name.toLowerCase().includes(r.chain_name.toLowerCase()) && (
                      <p className="text-xs text-ink-3">{r.chain_name}</p>
                    )}
                  </td>
                  <td className="hidden px-2 py-3 text-ink-2 sm:table-cell">{date(r.purchased_at, true)}</td>
                  <td className="tabular hidden px-2 py-3 text-ink-2 md:table-cell">{r.line_count}</td>
                  <td className="px-2 py-3">
                    <ReceiptStatusBadge status={r.status} reviewCount={r.review_count} />
                  </td>
                  <td className="tabular px-4 py-3 text-right sm:px-5">{nok(r.total)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>
      {receipts.data && receipts.data.total > PAGE && (
        <div className="mt-4 flex items-center justify-between text-sm text-ink-2">
          <Button size="sm" disabled={page === 0} onClick={() => setPage((p) => p - 1)}>
            {t("common.previous")}
          </Button>
          <span>
            {page * PAGE + 1}–{Math.min((page + 1) * PAGE, receipts.data.total)} / {receipts.data.total}
          </span>
          <Button size="sm" disabled={(page + 1) * PAGE >= receipts.data.total} onClick={() => setPage((p) => p + 1)}>
            {t("common.next")}
          </Button>
        </div>
      )}
    </>
  );
}
