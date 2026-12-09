import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { AlertTriangle, ArrowLeft, Check, Pencil, RefreshCw, Trash2, X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { api, receiptFileUrl, unwrap, type S } from "../api/client";
import { Badge, Button, Card, CardHeader, ErrorNote, Field, Input, PageHeader, Select, Spinner } from "../components/ui";
import { date, nok, num, unitPrice } from "../lib/format";
import { ReceiptStatusBadge } from "./Receipts";

export function ReceiptPage() {
  const { t } = useTranslation();
  const { id } = useParams({ from: "/app/receipts/$id" });
  const qc = useQueryClient();
  const navigate = useNavigate();

  const receipt = useQuery({
    queryKey: ["receipts", "detail", id],
    queryFn: () => unwrap(api.GET("/api/v1/receipts/{id}", { params: { path: { id } } })),
    refetchInterval: (q) => (["pending", "processing"].includes(q.state.data?.status ?? "") ? 3000 : false),
  });

  const invalidate = () => {
    qc.invalidateQueries({ queryKey: ["receipts"] });
    qc.invalidateQueries({ queryKey: ["stats"] });
    qc.invalidateQueries({ queryKey: ["review"] });
  };

  const reprocess = useMutation({
    mutationFn: () => unwrap(api.POST("/api/v1/receipts/{id}/reprocess", { params: { path: { id } } })),
    onSuccess: invalidate,
  });
  const remove = useMutation({
    mutationFn: () => unwrap(api.DELETE("/api/v1/receipts/{id}", { params: { path: { id } } })),
    onSuccess: () => {
      invalidate();
      navigate({ to: "/receipts" });
    },
  });

  if (receipt.isLoading) return <Spinner />;
  if (!receipt.data) return <ErrorNote error={receipt.error} />;
  const r = receipt.data;
  const busy = r.status === "pending" || r.status === "processing";
  const lineSum = r.lines.reduce((s, l) => s + l.total_price, 0);

  return (
    <>
      <Link to="/receipts" className="mb-3 inline-flex items-center gap-1 text-sm text-ink-2 hover:text-ink">
        <ArrowLeft className="size-4" aria-hidden /> {t("receipts.title")}
      </Link>
      <PageHeader
        title={r.store_name ?? t("common.unknownStore")}
        subtitle={
          <span className="flex flex-wrap items-center gap-2">
            {r.chain_name && <span>{r.chain_name}</span>}
            <span>{date(r.purchased_at, true)}</span>
            <ReceiptStatusBadge status={r.status} reviewCount={r.review_count} />
          </span>
        }
        actions={
          <>
            <Button size="sm" onClick={() => reprocess.mutate()} loading={reprocess.isPending} disabled={busy}>
              <RefreshCw className="size-4" aria-hidden /> {t("receipt.reprocess")}
            </Button>
            <Button
              size="sm"
              variant="danger"
              onClick={() => confirm(t("receipt.confirmDelete")) && remove.mutate()}
              loading={remove.isPending}
            >
              <Trash2 className="size-4" aria-hidden /> {t("common.delete")}
            </Button>
          </>
        }
      />

      {busy && (
        <Card className="mb-5 p-4 text-sm text-ink-2">
          {t("receipt.processing")}
        </Card>
      )}
      {r.status === "failed" && (
        <Card className="mb-5 p-4">
          <p className="text-sm text-bad">{t("receipt.failed")}</p>
          {r.error && <pre className="mt-2 overflow-x-auto text-xs whitespace-pre-wrap text-ink-3">{r.error}</pre>}
        </Card>
      )}

      <div className="grid gap-5 lg:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
        <ReceiptFile id={id} mime={r.file_mime ?? null} />
        <div className="space-y-5">
          {r.review_notes.length > 0 && <ReceiptNotes receipt={r} lineSum={lineSum} onChange={invalidate} />}
          <ReceiptHeaderEditor receipt={r} onChange={invalidate} />
          <Card>
            <CardHeader
              title={t("receipt.lines")}
              subtitle={t("receipt.lineSum", { sum: nok(lineSum), count: r.lines.length })}
            />
            <ul className="mt-2 divide-y divide-line">
              {r.lines.map((l) => (
                <LineRow key={l.id} line={l} onChange={invalidate} />
              ))}
            </ul>
          </Card>
        </div>
      </div>
    </>
  );
}

function ReceiptFile({ id, mime }: { id: string; mime: string | null }) {
  const { t } = useTranslation();
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let current: string | null = null;
    let cancelled = false;
    setUrl(null);
    setFailed(false);
    receiptFileUrl(id)
      .then((u) => {
        if (cancelled) return URL.revokeObjectURL(u);
        current = u;
        setUrl(u);
      })
      .catch(() => !cancelled && setFailed(true));
    return () => {
      cancelled = true;
      if (current) URL.revokeObjectURL(current);
    };
  }, [id]);

  return (
    <Card className="overflow-hidden lg:sticky lg:top-6 lg:self-start">
      {failed ? (
        <p className="p-4 text-sm text-ink-3">{t("receipt.fileMissing")}</p>
      ) : !url ? (
        <Spinner />
      ) : mime === "application/pdf" ? (
        <object data={url} type="application/pdf" className="h-[75vh] w-full" aria-label={t("receipt.original")}>
          <a href={url} target="_blank" rel="noreferrer" className="block p-4 text-sm text-accent underline">
            {t("receipt.openPdf")}
          </a>
        </object>
      ) : (
        <a href={url} target="_blank" rel="noreferrer">
          <img src={url} alt={t("receipt.original")} className="max-h-[75vh] w-full bg-surface-0 object-contain" />
        </a>
      )}
    </Card>
  );
}

function ReceiptNotes({ receipt, lineSum, onChange }: { receipt: S["ReceiptDetail"]; lineSum: number; onChange: () => void }) {
  const { t } = useTranslation();
  const clear = useMutation({
    mutationFn: () =>
      unwrap(api.PATCH("/api/v1/receipts/{id}", { params: { path: { id: receipt.id } }, body: { clear_notes: true } })),
    onSuccess: onChange,
  });
  return (
    <Card className="border-[color-mix(in_srgb,var(--status-warning)_60%,transparent)] p-4">
      <div className="flex items-start gap-3">
        <AlertTriangle className="mt-0.5 size-5 shrink-0 text-[var(--status-warning)]" aria-hidden />
        <div className="flex-1 space-y-1 text-sm">
          {receipt.review_notes.map((n) => (
            <p key={n}>
              {t(`notes.${n}`, {
                total: nok(receipt.total),
                sum: nok(lineSum),
                defaultValue: n,
              })}
            </p>
          ))}
        </div>
        <Button size="sm" onClick={() => clear.mutate()} loading={clear.isPending}>
          {t("receipt.markOk")}
        </Button>
      </div>
    </Card>
  );
}

function ReceiptHeaderEditor({ receipt, onChange }: { receipt: S["ReceiptDetail"]; onChange: () => void }) {
  const { t } = useTranslation();
  const [editing, setEditing] = useState(false);
  const chains = useQuery({ queryKey: ["chains"], queryFn: () => unwrap(api.GET("/api/v1/chains")), enabled: editing });
  const toLocalInput = (iso?: string | null) => {
    if (!iso) return "";
    const d = new Date(iso);
    d.setMinutes(d.getMinutes() - d.getTimezoneOffset());
    return d.toISOString().slice(0, 16);
  };
  const [when, setWhen] = useState(toLocalInput(receipt.purchased_at));
  const [total, setTotal] = useState(receipt.total?.toString() ?? "");
  const [storeName, setStoreName] = useState(receipt.store_name ?? "");
  const [chainId, setChainId] = useState(receipt.chain_id ?? "");

  const save = useMutation({
    mutationFn: () =>
      unwrap(
        api.PATCH("/api/v1/receipts/{id}", {
          params: { path: { id: receipt.id } },
          body: {
            purchased_at: when ? new Date(when).toISOString() : undefined,
            total: total ? Number(total.replace(",", ".")) : undefined,
            store_name: storeName && storeName !== receipt.store_name ? storeName : undefined,
            chain_id: chainId || undefined,
          },
        }),
      ),
    onSuccess: () => {
      setEditing(false);
      onChange();
    },
  });

  if (!editing) {
    return (
      <Card className="flex flex-wrap items-center gap-x-6 gap-y-2 p-4 text-sm">
        <div>
          <p className="text-ink-3">{t("receipts.total")}</p>
          <p className="tabular text-lg font-semibold">{nok(receipt.total)}</p>
        </div>
        <div>
          <p className="text-ink-3">{t("receipts.date")}</p>
          <p>{date(receipt.purchased_at, true)}</p>
        </div>
        <div className="flex-1">
          <p className="text-ink-3">{t("receipts.store")}</p>
          <p>{receipt.store_name ?? "–"}</p>
        </div>
        <Button size="sm" variant="ghost" onClick={() => setEditing(true)}>
          <Pencil className="size-4" aria-hidden /> {t("common.edit")}
        </Button>
      </Card>
    );
  }
  return (
    <Card className="space-y-3 p-4">
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t("receipts.date")}>
          <Input type="datetime-local" value={when} onChange={(e) => setWhen(e.target.value)} />
        </Field>
        <Field label={t("receipts.total")}>
          <Input inputMode="decimal" value={total} onChange={(e) => setTotal(e.target.value)} />
        </Field>
        <Field label={t("receipts.store")}>
          <Input value={storeName} onChange={(e) => setStoreName(e.target.value)} />
        </Field>
        <Field label={t("receipts.chain")}>
          <Select value={chainId} onChange={(e) => setChainId(e.target.value)}>
            <option value="">–</option>
            {chains.data?.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name}
              </option>
            ))}
          </Select>
        </Field>
      </div>
      <ErrorNote error={save.error} />
      <div className="flex justify-end gap-2">
        <Button size="sm" variant="ghost" onClick={() => setEditing(false)}>
          {t("common.cancel")}
        </Button>
        <Button size="sm" variant="primary" onClick={() => save.mutate()} loading={save.isPending}>
          {t("common.save")}
        </Button>
      </div>
    </Card>
  );
}

function LineRow({ line, onChange }: { line: S["ReceiptLine"]; onChange: () => void }) {
  const { t } = useTranslation();
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState(line.raw_text);
  const [qty, setQty] = useState(String(line.quantity));
  const [unit, setUnit] = useState(line.quantity_unit);
  const [price, setPrice] = useState(String(line.total_price));

  const save = useMutation({
    mutationFn: () =>
      unwrap(
        api.PATCH("/api/v1/lines/{id}", {
          params: { path: { id: line.id } },
          body: {
            raw_text: text,
            quantity: Number(qty.replace(",", ".")),
            quantity_unit: unit,
            total_price: Number(price.replace(",", ".")),
          },
        }),
      ),
    onSuccess: () => {
      setEditing(false);
      onChange();
    },
  });
  const remove = useMutation({
    mutationFn: () => unwrap(api.DELETE("/api/v1/lines/{id}", { params: { path: { id: line.id } } })),
    onSuccess: onChange,
  });

  if (editing) {
    return (
      <li className="space-y-2 px-4 py-3 sm:px-5">
        <Input value={text} onChange={(e) => setText(e.target.value)} aria-label={t("receipt.text")} />
        <div className="flex flex-wrap items-center gap-2">
          <Input className="w-24" inputMode="decimal" value={qty} onChange={(e) => setQty(e.target.value)} aria-label={t("receipt.quantity")} />
          <Select className="w-24" value={unit} onChange={(e) => setUnit(e.target.value)} aria-label={t("receipt.unit")}>
            <option value="pcs">{t("units.pcs")}</option>
            <option value="kg">kg</option>
            <option value="l">l</option>
          </Select>
          <Input className="w-28" inputMode="decimal" value={price} onChange={(e) => setPrice(e.target.value)} aria-label={t("receipt.price")} />
          <div className="ml-auto flex gap-1">
            <Button size="sm" variant="danger" onClick={() => remove.mutate()} loading={remove.isPending} aria-label={t("common.delete")}>
              <Trash2 className="size-4" />
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setEditing(false)} aria-label={t("common.cancel")}>
              <X className="size-4" />
            </Button>
            <Button size="sm" variant="primary" onClick={() => save.mutate()} loading={save.isPending} aria-label={t("common.save")}>
              <Check className="size-4" />
            </Button>
          </div>
        </div>
        <ErrorNote error={save.error ?? remove.error} />
      </li>
    );
  }

  return (
    <li className="group flex items-start gap-3 px-4 py-3 sm:px-5">
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          {line.product_id ? (
            <Link to="/products/$id" params={{ id: line.product_id }} className="font-medium hover:underline">
              {line.product_name}
            </Link>
          ) : (
            <span className="font-medium">{line.is_deposit ? t("receipt.deposit") : line.raw_text}</span>
          )}
          {line.variant_label && <span className="text-sm text-ink-3">{line.variant_label}</span>}
          {line.needs_review && (
            <Link to="/review">
              <Badge tone="warn">{t(`reasons.${line.review_reason}`, { defaultValue: t("status.needs_review") })}</Badge>
            </Link>
          )}
        </div>
        <p className="mt-0.5 font-mono text-xs text-ink-3">{line.raw_text}</p>
        <LineDetails line={line} />
      </div>
      <span className="tabular text-sm">{nok(line.total_price)}</span>
      <button
        onClick={() => setEditing(true)}
        className="rounded p-1 text-ink-3 opacity-60 hover:bg-surface-0 hover:text-ink group-hover:opacity-100"
        aria-label={t("common.edit")}
      >
        <Pencil className="size-3.5" />
      </button>
    </li>
  );
}

/** "0,834 kg · 29,90 kr/kg · rabatt 10,00 kr", only the parts that apply. */
function LineDetails({ line }: { line: S["ReceiptLine"] }) {
  const { t } = useTranslation();
  const parts: ReactNode[] = [];
  if (line.quantity !== 1 || line.quantity_unit !== "pcs") {
    parts.push(`${num(line.quantity, 3)} ${line.quantity_unit === "pcs" ? t("units.pcs") : line.quantity_unit}`);
  }
  if (line.price_per_unit != null) parts.push(unitPrice(line.price_per_unit, line.unit_kind));
  if (line.discount > 0) parts.push(<span className="text-good">{t("receipt.discount", { amount: nok(line.discount) })}</span>);
  if (parts.length === 0) return null;
  return (
    <p className="mt-0.5 text-xs text-ink-3">
      {parts.map((part, i) => (
        <span key={i}>
          {i > 0 && " · "}
          {part}
        </span>
      ))}
    </p>
  );
}
