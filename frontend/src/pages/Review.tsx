import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import clsx from "clsx";
import { AlertTriangle, CheckCircle2, Search } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap, type S } from "../api/client";
import { TagPicker, useTags } from "../components/TagPicker";
import { Badge, Button, Card, Empty, ErrorNote, Field, Input, PageHeader, Select, Spinner } from "../components/ui";
import { date, nok, num } from "../lib/format";

interface Suggestion {
  product_name?: string;
  brand?: string | null;
  unit_kind?: string | null;
  pack_size?: number | null;
  pack_unit?: string | null;
  sold_loose?: boolean;
  tags?: string[];
}

export function ReviewPage() {
  const { t } = useTranslation();
  const queue = useQuery({ queryKey: ["review"], queryFn: () => unwrap(api.GET("/api/v1/review")) });

  if (queue.isLoading) return <Spinner />;
  const lines = queue.data?.lines ?? [];
  const receipts = queue.data?.receipts ?? [];

  return (
    <>
      <PageHeader title={t("review.title")} subtitle={t("review.subtitle")} />
      {lines.length === 0 && receipts.length === 0 ? (
        <Card>
          <Empty icon={<CheckCircle2 className="size-10 text-good" />} title={t("review.allDone")}>
            {t("review.allDoneBody")}
          </Empty>
        </Card>
      ) : (
        <div className="space-y-6">
          {receipts.length > 0 && (
            <section>
              <h2 className="mb-2 text-sm font-semibold text-ink-2">{t("review.receiptProblems")}</h2>
              <Card>
                <ul className="divide-y divide-line">
                  {receipts.map((r) => (
                    <li key={r.id}>
                      <Link to="/receipts/$id" params={{ id: r.id }} className="flex items-start gap-3 px-4 py-3 hover:bg-surface-0 sm:px-5">
                        <AlertTriangle className="mt-0.5 size-4 shrink-0 text-[var(--status-warning)]" aria-hidden />
                        <div className="min-w-0 flex-1 text-sm">
                          <p className="font-medium">
                            {r.store_name ?? t("common.unknownStore")} · {date(r.purchased_at)}
                          </p>
                          {r.status === "failed" ? (
                            <p className="text-bad">{t("receipt.failed")}</p>
                          ) : (
                            r.review_notes.map((n) => (
                              <p key={n} className="text-ink-2">
                                {t(`notes.${n}`, { total: nok(r.total), sum: nok(r.line_sum), defaultValue: n })}
                              </p>
                            ))
                          )}
                        </div>
                      </Link>
                    </li>
                  ))}
                </ul>
              </Card>
            </section>
          )}
          {lines.length > 0 && (
            <section>
              <h2 className="mb-2 text-sm font-semibold text-ink-2">{t("review.products", { count: lines.length })}</h2>
              <div className="space-y-3">
                {lines.map((l) => (
                  <ReviewCard key={l.id} item={l} />
                ))}
              </div>
            </section>
          )}
        </div>
      )}
    </>
  );
}

type Mode = { kind: "pick" } | { kind: "size"; product: { id: string; name: string; unit_kind: string; variants: S["VariantBrief"][] } } | { kind: "new" };

function ReviewCard({ item }: { item: S["ReviewLine"] }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const suggestion = (item.suggestion ?? {}) as Suggestion;

  // Product already known (only the size is missing): go straight to the size question.
  const initial: Mode =
    item.review_reason === "unknown_size" && item.product_id
      ? {
          kind: "size",
          product: {
            id: item.product_id,
            name: item.product_name ?? "",
            unit_kind: item.unit_kind ?? "weight",
            variants: item.candidates.find((c) => c.id === item.product_id)?.variants ?? [],
          },
        }
      : { kind: "pick" };
  const [mode, setMode] = useState<Mode>(initial);
  const [done, setDone] = useState<string | null>(null);

  const resolve = useMutation({
    mutationFn: (body: S["ResolveLine"]) =>
      unwrap(api.POST("/api/v1/lines/{id}/resolve", { params: { path: { id: item.id } }, body })),
    onSuccess: (res) => {
      setDone(
        res.also_resolved > 0
          ? t("review.resolvedMore", { count: res.also_resolved })
          : t("review.resolved"),
      );
      setTimeout(() => {
        qc.invalidateQueries({ queryKey: ["review"] });
        qc.invalidateQueries({ queryKey: ["receipts"] });
        qc.invalidateQueries({ queryKey: ["stats"] });
      }, 900);
    },
  });

  // A confirmed suggestion counts as an answer too.
  const accept = () => {
    if (item.product_id && item.variant_id) {
      resolve.mutate({ product_id: item.product_id, ...sizeFromVariant(item) });
    }
  };

  return (
    <Card className={clsx("p-4 sm:p-5", done && "opacity-60")}>
      <div className="flex flex-wrap items-start gap-x-4 gap-y-1">
        <div className="min-w-0 flex-1">
          <p className="font-mono text-sm font-semibold">{item.raw_text}</p>
          <p className="mt-0.5 text-xs text-ink-3">
            {item.store_name ?? item.chain_name ?? t("common.unknownStore")} · {date(item.purchased_at)} ·{" "}
            <Link to="/receipts/$id" params={{ id: item.receipt_id }} className="underline">
              {t("review.openReceipt")}
            </Link>
          </p>
        </div>
        <div className="text-right text-sm">
          <p className="tabular font-medium">{nok(item.total_price)}</p>
          {(item.quantity !== 1 || item.quantity_unit !== "pcs") && (
            <p className="text-xs text-ink-3">
              {num(item.quantity, 3)} {item.quantity_unit === "pcs" ? t("units.pcs") : item.quantity_unit}
            </p>
          )}
        </div>
      </div>

      <p className="mt-3 text-sm text-ink-2">
        <Badge tone="warn">{t(`reasons.${item.review_reason}`, { defaultValue: item.review_reason ?? "" })}</Badge>{" "}
        {t(`reasonHelp.${item.review_reason}`, { name: item.product_name ?? suggestion.product_name ?? "", defaultValue: "" })}
      </p>

      {done ? (
        <p className="mt-3 flex items-center gap-2 text-sm text-good">
          <CheckCircle2 className="size-4" aria-hidden /> {done}
        </p>
      ) : (
        <div className="mt-4">
          {item.review_reason === "low_confidence" && item.product_id && mode.kind === "pick" && (
            <div className="mb-4 flex flex-wrap items-center gap-2 rounded-lg bg-surface-0 px-3 py-2 text-sm">
              <span className="flex-1">
                {t("review.suggested")}: <strong>{item.product_name}</strong> {item.variant_label}
              </span>
              <Button size="sm" variant="primary" onClick={accept} loading={resolve.isPending}>
                {t("review.confirm")}
              </Button>
            </div>
          )}

          {mode.kind === "pick" && (
            <ProductPicker
              item={item}
              onPick={(p) => {
                if (p.unit_kind === "piece" || item.quantity_unit !== "pcs") {
                  resolve.mutate({ product_id: p.id, sold_loose: item.quantity_unit !== "pcs" });
                } else {
                  setMode({ kind: "size", product: p });
                }
              }}
              onNew={() => setMode({ kind: "new" })}
              onNotProduct={() => resolve.mutate({ not_a_product: true })}
            />
          )}
          {mode.kind === "size" && (
            <SizeQuestion
              product={mode.product}
              suggestion={suggestion}
              onAnswer={(size) => resolve.mutate({ product_id: mode.product.id, ...size })}
              onBack={() => setMode({ kind: "pick" })}
              pending={resolve.isPending}
            />
          )}
          {mode.kind === "new" && (
            <NewProductForm
              item={item}
              suggestion={suggestion}
              onSubmit={(body) => resolve.mutate(body)}
              onBack={() => setMode({ kind: "pick" })}
              pending={resolve.isPending}
            />
          )}
          <div className="mt-3">
            <ErrorNote error={resolve.error} />
          </div>
        </div>
      )}
    </Card>
  );
}

function sizeFromVariant(item: S["ReviewLine"]): Partial<S["ResolveLine"]> {
  const variant = item.candidates.flatMap((c) => c.variants).find((v) => v.id === item.variant_id);
  if (!variant || variant.size_value == null) return { sold_loose: true };
  return variantSize(variant.size_value, item.unit_kind ?? "piece");
}

/** Converts a base-unit size (kg / l / pcs) back to an answer the API accepts. */
function variantSize(size: number, unitKind: string): Partial<S["ResolveLine"]> {
  const unit = unitKind === "weight" ? "kg" : unitKind === "volume" ? "l" : "pcs";
  return { pack_size: size, pack_unit: unit };
}

function ProductPicker({
  item,
  onPick,
  onNew,
  onNotProduct,
}: {
  item: S["ReviewLine"];
  onPick: (p: { id: string; name: string; unit_kind: string; variants: S["VariantBrief"][] }) => void;
  onNew: () => void;
  onNotProduct: () => void;
}) {
  const { t } = useTranslation();
  const [query, setQuery] = useState("");
  const search = useQuery({
    queryKey: ["products", "search", query],
    queryFn: () => unwrap(api.GET("/api/v1/products", { params: { query: { q: query, limit: 6 } } })),
    enabled: query.trim().length >= 2,
  });

  return (
    <div className="space-y-3">
      {item.candidates.length > 0 && (
        <div>
          <p className="mb-1.5 text-xs font-medium text-ink-3">{t("review.isItOneOf")}</p>
          <div className="flex flex-wrap gap-2">
            {item.candidates.map((c) => (
              <Button key={c.id} size="sm" onClick={() => onPick(c)}>
                {c.brand && !c.name.toLowerCase().includes(c.brand.toLowerCase()) ? `${c.brand} ` : ""}
                {c.name}
              </Button>
            ))}
          </div>
        </div>
      )}
      <div className="relative">
        <Search className="pointer-events-none absolute top-3 left-3 size-4 text-ink-3" aria-hidden />
        <Input className="pl-9" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("review.searchProduct")} />
      </div>
      {search.data && search.data.items.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {search.data.items.map((p) => (
            <Button key={p.id} size="sm" onClick={() => onPick({ id: p.id, name: p.name, unit_kind: p.unit_kind, variants: [] })}>
              {p.name}
            </Button>
          ))}
        </div>
      )}
      <div className="flex flex-wrap gap-2 pt-1">
        <Button size="sm" variant="primary" onClick={onNew}>
          {t("review.newProduct")}
        </Button>
        <Button size="sm" variant="ghost" onClick={onNotProduct}>
          {t("review.notProduct")}
        </Button>
      </div>
    </div>
  );
}

const SIZE_UNITS: Record<string, string[]> = { weight: ["g", "kg"], volume: ["ml", "cl", "dl", "l"], piece: ["pcs"] };

function SizeQuestion({
  product,
  suggestion,
  onAnswer,
  onBack,
  pending,
}: {
  product: { id: string; name: string; unit_kind: string; variants: S["VariantBrief"][] };
  suggestion: Suggestion;
  onAnswer: (size: Partial<S["ResolveLine"]>) => void;
  onBack: () => void;
  pending: boolean;
}) {
  const { t } = useTranslation();
  const units = SIZE_UNITS[product.unit_kind] ?? ["pcs"];
  const [value, setValue] = useState(suggestion.pack_size?.toString() ?? "");
  const [unit, setUnit] = useState(suggestion.pack_unit && units.includes(suggestion.pack_unit) ? suggestion.pack_unit : units[0]);
  const sized = product.variants.filter((v) => v.size_value != null);

  return (
    <div className="space-y-3">
      <p className="text-sm font-medium">{t("review.whichSize", { name: product.name })}</p>
      {sized.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {sized.map((v) => (
            <Button key={v.id} size="sm" onClick={() => onAnswer(variantSize(v.size_value!, product.unit_kind))} disabled={pending}>
              {v.label}
            </Button>
          ))}
        </div>
      )}
      <div className="flex flex-wrap items-end gap-2">
        <Field label={t("review.otherSize")}>
          <Input className="w-28" inputMode="decimal" value={value} onChange={(e) => setValue(e.target.value)} />
        </Field>
        <Select className="w-24" value={unit} onChange={(e) => setUnit(e.target.value)} aria-label={t("receipt.unit")}>
          {units.map((u) => (
            <option key={u} value={u}>
              {u === "pcs" ? t("units.pcs") : u}
            </option>
          ))}
        </Select>
        <Button
          variant="primary"
          disabled={!value}
          loading={pending}
          onClick={() => onAnswer({ pack_size: Number(value.replace(",", ".")), pack_unit: unit })}
        >
          {t("common.save")}
        </Button>
      </div>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="ghost" onClick={() => onAnswer({ sold_loose: true })} disabled={pending}>
          {t("review.loose")}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => onAnswer({})} disabled={pending}>
          {t("review.dontKnow")}
        </Button>
        <Button size="sm" variant="ghost" onClick={onBack}>
          {t("review.otherProduct")}
        </Button>
      </div>
    </div>
  );
}

function NewProductForm({
  item,
  suggestion,
  onSubmit,
  onBack,
  pending,
}: {
  item: S["ReviewLine"];
  suggestion: Suggestion;
  onSubmit: (body: S["ResolveLine"]) => void;
  onBack: () => void;
  pending: boolean;
}) {
  const { t } = useTranslation();
  const tags = useTags();
  const initialTags = useMemo(
    () => (tags.data ?? []).filter((x) => suggestion.tags?.includes(x.slug)).map((x) => x.id),
    [tags.data, suggestion.tags],
  );
  const [name, setName] = useState(suggestion.product_name ?? item.raw_text);
  const [brand, setBrand] = useState(suggestion.brand ?? "");
  const [kind, setKind] = useState<S["UnitKind"]>(
    item.quantity_unit === "kg" ? "weight" : ((suggestion.unit_kind as S["UnitKind"]) ?? "weight"),
  );
  const [tagIds, setTagIds] = useState<string[] | null>(null);
  const loose = item.quantity_unit !== "pcs";
  const [size, setSize] = useState(suggestion.pack_size?.toString() ?? "");
  const units = SIZE_UNITS[kind];
  const [unit, setUnit] = useState(suggestion.pack_unit && units.includes(suggestion.pack_unit) ? suggestion.pack_unit : units[0]);

  return (
    <form
      className="space-y-3"
      onSubmit={(e) => {
        e.preventDefault();
        onSubmit({
          new_product: { name, brand: brand || null, unit_kind: kind, tag_ids: tagIds ?? initialTags },
          sold_loose: loose,
          ...(size && !loose && kind !== "piece" ? { pack_size: Number(size.replace(",", ".")), pack_unit: unit } : {}),
        });
      }}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t("product.name")}>
          <Input value={name} onChange={(e) => setName(e.target.value)} required />
        </Field>
        <Field label={t("product.brand")}>
          <Input value={brand} onChange={(e) => setBrand(e.target.value)} />
        </Field>
        <Field label={t("product.unitKind")} hint={t("product.unitKindHint")}>
          <Select
            value={kind}
            onChange={(e) => {
              const k = e.target.value as S["UnitKind"];
              setKind(k);
              setUnit(SIZE_UNITS[k][0]);
            }}
          >
            <option value="weight">{t("unitKind.weight")}</option>
            <option value="volume">{t("unitKind.volume")}</option>
            <option value="piece">{t("unitKind.piece")}</option>
          </Select>
        </Field>
        {!loose && kind !== "piece" && (
          <Field label={t("product.packSize")} hint={t("product.packSizeHint")}>
            <div className="flex gap-2">
              <Input inputMode="decimal" value={size} onChange={(e) => setSize(e.target.value)} />
              <Select className="w-24" value={unit} onChange={(e) => setUnit(e.target.value)} aria-label={t("receipt.unit")}>
                {units.map((u) => (
                  <option key={u} value={u}>
                    {u}
                  </option>
                ))}
              </Select>
            </div>
          </Field>
        )}
      </div>
      <Field label={t("product.tags")}>
        <TagPicker value={tagIds ?? initialTags} onChange={setTagIds} />
      </Field>
      <div className="flex gap-2">
        <Button type="submit" variant="primary" loading={pending}>
          {t("review.createAndLink")}
        </Button>
        <Button type="button" variant="ghost" onClick={onBack}>
          {t("common.back")}
        </Button>
      </div>
    </form>
  );
}
