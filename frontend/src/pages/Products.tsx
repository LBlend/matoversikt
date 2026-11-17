import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import clsx from "clsx";
import { Package, Search } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap } from "../api/client";
import { useTags } from "../components/TagPicker";
import { Badge, Card, Empty, Input, PageHeader, Spinner } from "../components/ui";
import { tagName } from "../i18n";
import { date, unitPrice } from "../lib/format";

export function ProductsPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const search = useSearch({ from: "/app/products" });
  const [text, setText] = useState(search.q ?? "");
  const tags = useTags();

  // Debounce typing into the URL (the URL is the source of truth for the query).
  useEffect(() => {
    const id = setTimeout(() => {
      if ((search.q ?? "") !== text) navigate({ to: "/products", search: { ...search, q: text || undefined }, replace: true });
    }, 250);
    return () => clearTimeout(id);
  }, [text, search, navigate]);

  const products = useQuery({
    queryKey: ["products", "list", search.q, search.tag],
    queryFn: () =>
      unwrap(api.GET("/api/v1/products", { params: { query: { q: search.q, tag_id: search.tag, limit: 200 } } })),
    placeholderData: (prev) => prev,
  });

  const topLevel = (tags.data ?? []).filter((x) => !x.parent_id && !x.is_attribute && x.product_count >= 0);
  const selected = tags.data?.find((x) => x.id === search.tag);
  const children = (tags.data ?? []).filter((x) => selected && x.parent_id === (selected.parent_id ?? selected.id));

  const chip = (id: string | undefined, label: string) => (
    <button
      key={id ?? "all"}
      onClick={() => navigate({ to: "/products", search: { ...search, tag: id } })}
      className={clsx(
        "rounded-full border px-3 py-1 text-sm whitespace-nowrap",
        search.tag === id ? "border-accent bg-accent text-accent-contrast" : "border-line bg-surface-2 text-ink-2 hover:text-ink",
      )}
    >
      {label}
    </button>
  );

  return (
    <>
      <PageHeader title={t("products.title")} subtitle={t("products.subtitle")} />
      <div className="relative mb-3">
        <Search className="pointer-events-none absolute top-3 left-3 size-4 text-ink-3" aria-hidden />
        <Input
          className="pl-9"
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder={t("products.searchPlaceholder")}
          aria-label={t("products.search")}
          type="search"
        />
      </div>
      <div className="mb-2 flex gap-2 overflow-x-auto pb-1">
        {chip(undefined, t("products.allCategories"))}
        {topLevel.map((x) => chip(x.id, tagName(x)))}
      </div>
      {selected && children.length > 0 && (
        <div className="mb-2 flex gap-2 overflow-x-auto pb-1">
          {children.map((x) => chip(x.id, tagName(x)))}
        </div>
      )}

      <Card className="mt-3">
        {products.isLoading ? (
          <Spinner />
        ) : !products.data?.items.length ? (
          <Empty icon={<Package className="size-10" />} title={t("products.empty")}>
            {search.q || search.tag ? t("products.emptyFiltered") : t("products.emptyBody")}
          </Empty>
        ) : (
          <ul className="divide-y divide-line">
            {products.data.items.map((p) => (
              <li key={p.id}>
                <Link to="/products/$id" params={{ id: p.id }} className="flex items-center gap-3 px-4 py-3 hover:bg-surface-0 sm:px-5">
                  <div className="min-w-0 flex-1">
                    <p className="truncate font-medium">
                      {p.name}
                      {p.brand && !p.name.toLowerCase().includes(p.brand.toLowerCase()) && (
                        <span className="font-normal text-ink-3"> · {p.brand}</span>
                      )}
                    </p>
                    <div className="mt-1 flex flex-wrap gap-1">
                      {p.tags.map((tag) => (
                        <Badge key={tag.id}>{tagName(tag)}</Badge>
                      ))}
                    </div>
                  </div>
                  <div className="text-right text-sm">
                    <p className="tabular">{unitPrice(p.last_price_per_unit, p.unit_kind)}</p>
                    <p className="text-xs text-ink-3">
                      {p.purchase_count > 0 ? t("products.bought", { count: p.purchase_count, date: date(p.last_purchased_at) }) : t("products.neverBought")}
                    </p>
                  </div>
                </Link>
              </li>
            ))}
          </ul>
        )}
      </Card>
      {products.data && products.data.total > products.data.items.length && (
        <p className="mt-3 text-center text-sm text-ink-3">{t("products.showing", { shown: products.data.items.length, total: products.data.total })}</p>
      )}
    </>
  );
}
