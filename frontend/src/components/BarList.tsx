import clsx from "clsx";
import type { ReactNode } from "react";
import { Swatch } from "./ui";

export interface BarItem {
  key: string;
  label: ReactNode;
  value: number;
  /** Optional identity color (shown as a swatch; the bar itself stays one hue). */
  color?: string;
  onClick?: () => void;
  extra?: ReactNode;
}

/**
 * Ranked horizontal bars as plain HTML: label, bar, value. Works as its own table view and stays
 * readable on phones. Bars share one hue because they encode magnitude, not identity.
 */
export function BarList({ items, format, max }: { items: BarItem[]; format: (v: number) => string; max?: number }) {
  const top = max ?? Math.max(...items.map((i) => i.value), 0);
  return (
    <ul className="space-y-2.5">
      {items.map((item) => {
        const width = top > 0 ? Math.max((item.value / top) * 100, 0.5) : 0;
        const Row = item.onClick ? "button" : "div";
        return (
          <li key={item.key}>
            <Row
              onClick={item.onClick}
              className={clsx(
                "group grid w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 text-left text-sm",
                item.onClick && "cursor-pointer",
              )}
            >
              <span className="flex min-w-0 items-center gap-2 text-ink">
                {item.color && <Swatch color={item.color} />}
                <span className={clsx("truncate", item.onClick && "group-hover:underline")}>{item.label}</span>
                {item.extra}
              </span>
              <span className="tabular text-ink-2">{format(item.value)}</span>
              <span className="col-span-2 h-2 overflow-hidden rounded-full bg-surface-0">
                <span className="block h-full rounded-full bg-[var(--series-1)]" style={{ width: `${width}%` }} />
              </span>
            </Row>
          </li>
        );
      })}
    </ul>
  );
}
