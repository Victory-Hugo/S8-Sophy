import {useEffect, useRef} from "react"
import {init, use, type ECharts, type EChartsCoreOption} from "echarts/core"
import {BarChart, LineChart, ScatterChart} from "echarts/charts"
import {CanvasRenderer} from "echarts/renderers"
import {DataZoomComponent, GridComponent, LegendComponent, MarkLineComponent, TooltipComponent} from "echarts/components"
import {rows, type Row} from "@/lib/engine"

use([CanvasRenderer, LineChart, BarChart, ScatterChart, TooltipComponent, GridComponent, DataZoomComponent, LegendComponent, MarkLineComponent])

export interface Series {
  name: string
  data: unknown[]
  kind?: "line" | "bar" | "scatter"
  shade?: boolean
  dashed?: boolean
  colorGroup?: number
  threshold?: number
  categorical?: boolean
}
export function layers(data: Row[]): Series[] {
  const row = data[0]
  if (!row) return []
  const metadata = rows(row.layers)
  return rows(row.preview).map((layer, i) => {
    const meta = metadata[i]
    const type = String(meta?.kind || row.panel)
    const source = data.find(r => r.chain === meta?.chain && r.column === meta?.column)
    const discrete = type === "bar" && Array.isArray(source?.frequencies)
    const points = discrete ? rows(source.frequencies).map(f => [String(f.label), f.probability])
      : Array.isArray(layer.points) ? layer.points : []
    const boundary = source?.first_state
    return {
      name: String(layer.label), data: points, categorical: discrete,
      kind: ["histogram", "bar", "frequency"].includes(type) ? "bar" : ["joint","scatter","bubble","correlation"].includes(type) ? "scatter" : "line",
      shade: ["density", "kde"].includes(type),
      threshold: type === "trace" && meta?.state_origin === "0" && typeof boundary === "number"
        && Array.isArray(points[0]) && points[0][0] < boundary ? boundary : undefined,
    }
  })
}
interface Props { series: Series[]; dark: boolean; xLabel: string; reset: number; dataId: string }
export function Chart({ series, dark, xLabel, reset, dataId }: Props) {
  const ref = useRef<HTMLDivElement>(null)
  const chart = useRef<ECharts | null>(null)
  const previous = useRef("")
  useEffect(() => {
    if (!ref.current) return
    const instance = chart.current = init(ref.current, undefined, {renderer: "canvas"})
    const observer = new ResizeObserver(() => instance.resize())
    observer.observe(ref.current)
    return () => { observer.disconnect(); instance.dispose(); chart.current = null }
  }, [])
  useEffect(() => {
    const ink = dark ? "#c8d3df" : "#40566a"
    const line = dark ? "#354353" : "#dce3ea"
    const subtle = dark ? "#1e2a37" : "#f2f6fa"
    const colors = dark
      ? ["#4ed4bf", "#83adff", "#f9b565", "#bd9df8", "#fb8592", "#9aca72"]
      : ["#00877c", "#476ed1", "#ce7023", "#8456bc", "#bc4969", "#68952d"]
    const categorical = series.length > 0 && series.every(s => s.categorical)
    const options: EChartsCoreOption = {
      color: colors, backgroundColor: "transparent", animation: false,
      textStyle: {fontFamily: 'system-ui, sans-serif', fontSize: 11, color: ink},
      tooltip: {
        trigger: "axis", confine: true, renderMode: "richText", enterable: false,
        axisPointer: {type: "cross", lineStyle: {color: ink, opacity: 0.4}},
        backgroundColor: dark ? "#233344" : "#ffffff", borderColor: line,
        textStyle: {color: ink, fontSize: 12},
      },
      legend: {
        type: "scroll", left: 8, top: 6, right: 8, itemWidth: 20, itemHeight: 8, itemGap: 20,
        textStyle: {color: ink}, pageTextStyle: {color: ink},
      },
      grid: {left: 12, right: 28, top: 57, bottom: 80, containLabel: true},
      xAxis: {
        type: categorical ? "category" : "value", scale: true, name: categorical ? "Category" : xLabel, nameLocation: "middle", nameGap: 29,
        axisLine: {show: true, onZero: false, lineStyle: {color: line}},
        axisLabel: {hideOverlap: true, color: ink},
        nameTextStyle: {color: ink, fontSize: 11},
        splitLine: {lineStyle: {color: line, type: "dotted"}},
      },
      yAxis: {
        type: "value", scale: true, splitNumber: 5,
        splitLine: {lineStyle: {color: line}},
        axisLabel: {hideOverlap: true, color: ink, margin: 11},
      },
      dataZoom: [
        {type: "inside", filterMode: "none", throttle: 45},
        {type: "slider", filterMode: "none", bottom: 10, height: 24, borderColor: line,
          backgroundColor: subtle, fillerColor: dark ? "#34d9bf24" : "#00877c18",
          brushSelect: false, handleSize: "100%", moveHandleSize: 0, textStyle: {color: ink}},
      ],
      series: series.map((s, index) => ({
        name: s.name, data: s.data, type: s.kind ?? "line", showSymbol: s.data.length <= 36,
        markLine: s.threshold === undefined ? undefined : {
          silent: true, symbol: "none", data: [{xAxis: s.threshold}],
          lineStyle: {width: 1, color: colors[index % colors.length], type: "dashed"},
          label: {show: false},
        },
        symbol: "circle", symbolSize: s.kind === "scatter" ? 5 : 4,
        lineStyle: {width: 1.6, type: s.dashed ? "dashed" : "solid"},
        areaStyle: s.shade ? {opacity: 0.09} : undefined, emphasis: {focus: "series"},
        itemStyle: {color: colors[(s.colorGroup ?? index) % colors.length], opacity: s.kind === "bar" ? 0.78 : 1},
      })),
    }
    const key = dataId + "/" + reset + "/" + dark
    chart.current?.setOption(options, previous.current === key ? {replaceMerge: ["series"]} : {notMerge: true})
    previous.current = key
  }, [series, dark, xLabel, dataId, reset])
  return <div className="chart" data-testid="plot" ref={ref} role="img" aria-label={series.map(s => s.name).join(", ")} />
}
