import { axisStyle, baseOption, type ChartOption, type Colors } from "./Chart";
import { month as fmtMonth, nok } from "../lib/format";

/** Max categorical series before folding the rest into "Other". */
export const MAX_SERIES = 7;

export interface NamedSeries {
  name: string;
  values: number[];
}

/** Keeps the largest series and folds the rest into one "Other" series (never a generated 9th hue). */
export function foldSeries(series: NamedSeries[], otherLabel: string, max = MAX_SERIES): NamedSeries[] {
  if (series.length <= max) return series;
  const keep = series.slice(0, max);
  const rest = series.slice(max);
  const values = rest[0].values.map((_, i) => rest.reduce((sum, s) => sum + s.values[i], 0));
  return [...keep, { name: otherLabel, values }];
}

/** Monthly bars. One series = plain bars; several = stacked, with a 2px surface gap between segments. */
export function monthlyBars(months: string[], series: NamedSeries[], otherLabel: string) {
  return (c: Colors): ChartOption => {
    const stacked = series.length > 1;
    const colorFor = (name: string, i: number) => (name === otherLabel ? c.other : c.series[i % c.series.length]);
    return {
      ...baseOption(c),
      legend: stacked
        ? { top: 0, left: 0, icon: "roundRect", itemWidth: 10, itemHeight: 10, textStyle: { color: c.text2 } }
        : undefined,
      grid: { left: 8, right: 8, top: stacked ? 40 : 12, bottom: 4, containLabel: true },
      tooltip: {
        ...(baseOption(c).tooltip as object),
        trigger: "axis",
        axisPointer: { type: "shadow", shadowStyle: { color: c.grid, opacity: 0.5 } },
        valueFormatter: (v: unknown) => nok(Number(v), 0),
      },
      xAxis: {
        type: "category",
        data: months.map((m) => fmtMonth(m)),
        ...axisStyle(c),
        splitLine: { show: false },
      },
      yAxis: {
        type: "value",
        ...axisStyle(c),
        axisLabel: { color: c.muted, fontSize: 12, formatter: (v: number) => nok(v, 0) },
      },
      series: series.map((s, i) => ({
        name: s.name,
        type: "bar",
        stack: stacked ? "total" : undefined,
        barMaxWidth: 32,
        data: s.values.map((v) => (v === 0 ? null : Math.round(v * 100) / 100)),
        itemStyle: {
          color: colorFor(s.name, i),
          borderRadius: stacked ? 0 : [4, 4, 0, 0],
          borderColor: c.surface,
          borderWidth: stacked ? 1 : 0,
        },
        emphasis: { focus: stacked ? "series" : "none" },
      })),
    };
  };
}
