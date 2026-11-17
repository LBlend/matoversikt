import { BarChart, LineChart } from "echarts/charts";
import { GridComponent, LegendComponent, MarkLineComponent, TooltipComponent } from "echarts/components";
import * as echarts from "echarts/core";
import { CanvasRenderer } from "echarts/renderers";
import { useEffect, useRef } from "react";
import { cssVar, useTheme } from "../theme";

echarts.use([BarChart, LineChart, GridComponent, TooltipComponent, LegendComponent, MarkLineComponent, CanvasRenderer]);

export type ChartOption = echarts.EChartsCoreOption;

/** Colors for the current theme, read from the CSS tokens (validated reference palette). */
export function chartColors() {
  return {
    series: [1, 2, 3, 4, 5, 6, 7, 8].map((i) => cssVar(`--series-${i}`)),
    other: cssVar("--series-other"),
    text: cssVar("--text-primary"),
    text2: cssVar("--text-secondary"),
    muted: cssVar("--text-muted"),
    grid: cssVar("--grid"),
    surface: cssVar("--surface-1"),
    surface2: cssVar("--surface-2"),
    border: cssVar("--border"),
    neg: cssVar("--div-neg"),
    pos: cssVar("--div-pos"),
  };
}

export type Colors = ReturnType<typeof chartColors>;

/** Shared axis/tooltip styling: recessive grid and axes, text in text tokens. */
export function baseOption(c: Colors): ChartOption {
  return {
    animationDuration: 300,
    textStyle: { color: c.text2, fontFamily: "inherit" },
    grid: { left: 8, right: 16, top: 16, bottom: 8, containLabel: true },
    tooltip: {
      backgroundColor: c.surface2,
      borderColor: c.border,
      borderWidth: 1,
      textStyle: { color: c.text, fontSize: 13 },
      extraCssText: "box-shadow: 0 4px 16px rgba(0,0,0,.12); border-radius: 8px;",
    },
  };
}

export function axisStyle(c: Colors) {
  return {
    axisLine: { lineStyle: { color: c.border } },
    axisTick: { show: false },
    axisLabel: { color: c.muted, fontSize: 12 },
    splitLine: { lineStyle: { color: c.grid } },
  };
}

/**
 * ECharts wrapper. `build` receives the theme colors and returns the option, so charts are
 * rebuilt with the right steps when the theme changes (dark is selected, not inverted).
 */
export function Chart({
  build,
  height = 280,
  ariaLabel,
  onClick,
}: {
  build: (c: Colors) => ChartOption;
  height?: number;
  ariaLabel: string;
  onClick?: (params: { dataIndex: number; seriesIndex?: number; name: string }) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const chart = useRef<echarts.ECharts | null>(null);
  const { resolved } = useTheme();

  useEffect(() => {
    if (!ref.current) return;
    const instance = echarts.init(ref.current, undefined, { renderer: "canvas" });
    chart.current = instance;
    const ro = new ResizeObserver(() => instance.resize());
    ro.observe(ref.current);
    return () => {
      ro.disconnect();
      instance.dispose();
      chart.current = null;
    };
  }, []);

  useEffect(() => {
    chart.current?.setOption(build(chartColors()), { notMerge: true });
  }, [build, resolved]);

  useEffect(() => {
    const instance = chart.current;
    if (!instance || !onClick) return;
    const handler = (p: unknown) => onClick(p as { dataIndex: number; seriesIndex?: number; name: string });
    instance.on("click", handler);
    return () => {
      instance.off("click", handler);
    };
  }, [onClick]);

  return <div ref={ref} role="img" aria-label={ariaLabel} style={{ height, width: "100%" }} />;
}
