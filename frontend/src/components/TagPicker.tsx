import { useQuery } from "@tanstack/react-query";
import { X } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, unwrap, type S } from "../api/client";
import { tagName } from "../i18n";
import { Input } from "./ui";

export function useTags() {
  return useQuery({ queryKey: ["tags"], queryFn: () => unwrap(api.GET("/api/v1/tags")), staleTime: 5 * 60_000 });
}

/** "Ost" -> "Meieri › Ost" */
export function tagPath(tag: S["Tag"], all: S["Tag"][]): string {
  const parts = [tagName(tag)];
  let parent = all.find((t) => t.id === tag.parent_id);
  while (parent) {
    parts.unshift(tagName(parent));
    const next = parent.parent_id;
    parent = all.find((t) => t.id === next);
  }
  return parts.join(" › ");
}

export function TagPicker({ value, onChange }: { value: string[]; onChange: (ids: string[]) => void }) {
  const { t } = useTranslation();
  const tags = useTags();
  const [query, setQuery] = useState("");
  const all = useMemo(() => tags.data ?? [], [tags.data]);
  const matches = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return [];
    return all
      .filter((tag) => !value.includes(tag.id))
      .filter((tag) => tag.name_nb.toLowerCase().includes(q) || tag.name_en.toLowerCase().includes(q) || tag.slug.includes(q))
      .slice(0, 8);
  }, [all, query, value]);

  return (
    <div>
      <div className="mb-2 flex flex-wrap gap-1.5">
        {value.map((id) => {
          const tag = all.find((x) => x.id === id);
          if (!tag) return null;
          return (
            <span key={id} className="inline-flex items-center gap-1 rounded-full border border-line bg-surface-2 py-0.5 pr-1 pl-2.5 text-xs">
              {tagPath(tag, all)}
              <button
                type="button"
                onClick={() => onChange(value.filter((v) => v !== id))}
                className="rounded-full p-0.5 text-ink-3 hover:text-ink"
                aria-label={t("common.remove")}
              >
                <X className="size-3" />
              </button>
            </span>
          );
        })}
      </div>
      <div className="relative">
        <Input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("tags.search")} aria-label={t("tags.search")} />
        {matches.length > 0 && (
          <ul className="absolute z-10 mt-1 w-full overflow-hidden rounded-lg border border-line bg-surface-2 shadow-lg">
            {matches.map((tag) => (
              <li key={tag.id}>
                <button
                  type="button"
                  className="w-full px-3 py-2 text-left text-sm hover:bg-surface-0"
                  onClick={() => {
                    onChange([...value, tag.id]);
                    setQuery("");
                  }}
                >
                  {tagPath(tag, all)}
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}
