import { useEffect, useRef } from "react"
import { init, use, type ECharts, type EChartsCoreOption } from "echarts/core"
import { BarChart, LineChart, ScatterChart } from "echarts/charts"
import { CanvasRenderer } from "echarts/renderers"
import {
  DataZoomComponent,
  GridComponent,
  LegendComponent,
  MarkLineComponent,
  TooltipComponent,
} from "echarts/components"
import { chainPalette, palette, figureStyle, lineType, fillColor } from "@/lib/palette"
import type { Series } from "@/lib/series"
export { layers, type Series } from "@/lib/series"

use([
  CanvasRenderer,
  LineChart,
  BarChart,
  ScatterChart,
  TooltipComponent,
  GridComponent,
  DataZoomComponent,
  LegendComponent,
  MarkLineComponent,
])

interface Props {
  series: Series[]
  dark: boolean
  xLabel: string
  reset: number
  dataId: string
  compact?: boolean
}
export function Chart({ series, dark, xLabel, reset, dataId, compact = false }: Props) {
  const ref = useRef<HTMLDivElement>(null)
  const chart = useRef<ECharts | null>(null)
  const previous = useRef("")
  useEffect(() => {
    if (!ref.current) return
    const instance = (chart.current = init(ref.current, undefined, { renderer: "canvas" }))
    const observer = new ResizeObserver(() => instance.resize())
    observer.observe(ref.current)
    return () => {
      observer.disconnect()
      instance.dispose()
      chart.current = null
    }
  }, [])
  useEffect(() => {
    const ink = dark ? "#c8d3df" : "#40566a"
    const line = dark ? "#354353" : "#dce3ea"
    const subtle = dark ? "#1e2a37" : "#f2f6fa"
    const count = series.reduce((n, s, i) => Math.max(n, (s.colorGroup ?? i) + 1), 0)
    const colors = series.some((s) => s.chainContrast) ? chainPalette(count) : palette(count)
    const patterns = ["solid", [7, 3], [2, 3], [7, 2, 2, 2], [12, 4], [4, 2, 4, 5]]
    const symbols = ["circle", "diamond", "triangle", "rect", "roundRect"]
    const categorical = series.length > 0 && series.every((s) => s.categorical)
    const units = [...new Set(series.map((s) => s.unit || ""))]
    const options: EChartsCoreOption = {
      color: colors,
      backgroundColor: "transparent",
      animation: false,
      textStyle: { fontFamily: "system-ui, sans-serif", fontSize: 11, color: ink },
      tooltip: {
        trigger: series.every((s) => s.kind === "scatter") ? "item" : "axis",
        confine: true,
        renderMode: "richText",
        enterable: false,
        axisPointer: { type: "cross", lineStyle: { color: ink, opacity: 0.4 } },
        backgroundColor: dark ? "#233344" : "#ffffff",
        borderColor: line,
        textStyle: { color: ink, fontSize: 12 },
      },
      legend: {
        type: "scroll",
        left: 8,
        top: 6,
        right: 8,
        itemWidth: 20,
        itemHeight: 8,
        itemGap: 20,
        textStyle: { color: ink },
        pageTextStyle: { color: ink },
      },
      grid: {
        left: 12,
        right: 28,
        top: compact ? 42 : units.some(Boolean) ? 72 : 57,
        bottom: compact ? 48 : 80,
        containLabel: true,
      },
      xAxis: {
        type: categorical ? "category" : "value",
        scale: true,
        name: compact ? "" : categorical ? "Category" : xLabel,
        nameLocation: "middle",
        nameGap: 29,
        axisLine: { show: true, onZero: false, lineStyle: { color: line } },
        axisLabel: { hideOverlap: true, color: ink },
        nameTextStyle: { color: ink, fontSize: 11 },
        splitLine: { lineStyle: { color: line, type: "dotted" } },
      },
      yAxis: (units.length ? units : [""]).map((unit, i) => ({
        name: unit,
        nameLocation: "end",
        nameGap: 10,
        nameTextStyle: { color: ink, align: i ? "right" : "left", fontSize: 11 },
        position: i ? "right" : "left",
        type: "value",
        scale: true,
        splitNumber: 5,
        splitLine: { show: i === 0, lineStyle: { color: line } },
        axisLabel: { hideOverlap: true, color: ink, margin: 11 },
      })),
      dataZoom: [
        { type: "inside", filterMode: "none", throttle: 45 },
        {
          type: "slider",
          filterMode: "none",
          bottom: 10,
          height: compact ? 14 : 24,
          borderColor: line,
          backgroundColor: subtle,
          fillerColor: dark ? "#34d9bf24" : "#00877c18",
          brushSelect: false,
          handleSize: "100%",
          moveHandleSize: 0,
          textStyle: { color: ink },
        },
      ],
      series: series.map((s, index) => {
        const color = s.paint?.color ?? colors[s.colorGroup ?? index]
        return {
          name: s.name,
          data: s.data,
          yAxisIndex: units.indexOf(s.unit || ""),
          type: s.kind ?? "line",
          showSymbol: s.data.length <= 36,
          markLine:
            s.threshold === undefined
              ? undefined
              : {
                  silent: true,
                  symbol: "none",
                  data: [{ xAxis: s.threshold }],
                  lineStyle: { width: 1, color, type: "dashed" },
                  label: { show: false },
                },
          symbol: symbols[(s.traceIndex ?? 0) % symbols.length],
          symbolSize: s.kind === "scatter" ? (s.data.length < 100 ? 8 : 5) : 4,
          lineStyle: {
            width: s.dashed ? 1 : figureStyle.stroke,
            opacity: s.dashed ? (s.paint?.alpha ?? 1) : 1,
            type: s.paint
              ? lineType(s.paint)
              : s.dashed
                ? "dashed"
                : patterns[(colors.length > 11 ? index : s.traceIndex || 0) % patterns.length],
            color,
          },
          areaStyle: s.shade ? { color, opacity: s.paint?.alpha ?? figureStyle.density_fill } : undefined,
          emphasis: { focus: "series" },
          itemStyle:
            s.kind === "bar"
              ? {
                  color: fillColor(color, s.paint?.alpha ?? figureStyle.bar_fill),
                  borderColor: color,
                  borderWidth: figureStyle.bar_edge,
                }
              : { color, opacity: s.kind === "scatter" ? (s.paint?.alpha ?? figureStyle.scatter_alpha) : 1 },
        }
      }),
    }
    const key = dataId + "/" + reset + "/" + dark
    chart.current?.setOption(
      options,
      previous.current === key ? { replaceMerge: ["series"] } : { notMerge: true },
    )
    previous.current = key
  }, [series, dark, xLabel, dataId, reset, compact])
  return (
    <>
      {series.length > 11 && (
        <p className="chart-advice">
          Many layers can look alike. Select fewer parameters, or separate panels and compare line styles.
        </p>
      )}
      <div
        className="chart"
        data-testid="plot"
        ref={ref}
        role="img"
        aria-label={series.map((s) => s.name).join(", ")}
      />
    </>
  )
}
