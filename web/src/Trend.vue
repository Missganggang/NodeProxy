<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, watch } from 'vue'
import { init, use, type ECharts } from 'echarts/core'
import { CanvasRenderer } from 'echarts/renderers'
import { LineChart } from 'echarts/charts'
import { GridComponent, TooltipComponent } from 'echarts/components'
use([CanvasRenderer, LineChart, GridComponent, TooltipComponent])
const props = defineProps<{ servers: any[] }>()
const chart = ref<HTMLElement>()
let view: ECharts, observer: ResizeObserver
function paint() {
  const points = Array.from({ length: 24 }, (_, i) => Math.floor(Date.now() / 3600000) - 23 + i)
  const data = points.map((h) => {
    let total = 0,
      has = false
    for (const s of props.servers)
      for (let i = 1; i < s.trend.length; i++) {
        const t = s.trend[i]
        if (Math.floor(t[0] / 3600) === h) {
          total += Math.max(0, t[1] - s.trend[i - 1][1])
          has = true
        }
      }
    return has ? Math.round(total / 10485.76) / 100 : null
  })
  view?.setOption({
    grid: { left: 8, right: 20, bottom: 6, top: 16, containLabel: true },
    tooltip: { trigger: 'axis' },
    xAxis: {
      type: 'category',
      data: points.map((h) => new Date(h * 3600000).getHours() + ':00'),
      axisLabel: { color: '#8291a6' },
      axisTick: { show: false },
      axisLine: { show: false },
    },
    yAxis: {
      type: 'value',
      min: 0,
      axisLabel: { color: '#8291a6' },
      splitLine: { lineStyle: { color: '#8291a62a', type: 'dashed' } },
    },
    series: [
      {
        type: 'line',
        name: '用量 MiB',
        data,
        smooth: true,
        color: '#0ca580',
        areaStyle: { color: '#17bc9626' },
      },
    ],
  })
}
onMounted(() => {
  view = init(chart.value!)
  observer = new ResizeObserver(() => view.resize())
  observer.observe(chart.value!)
  paint()
})
watch(() => props.servers, paint)
onBeforeUnmount(() => {
  observer.disconnect()
  view.dispose()
})
</script>
<template><div class="trend" ref="chart"></div></template>
