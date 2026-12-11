<template>
  <div ref="chartEl" style="width:100%;height:260px" />
</template>

<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import * as echarts from 'echarts'
import type { Sample } from '../types'

const props = defineProps<{ samples: Sample[] }>()
const chartEl = ref<HTMLElement>()
let chart: echarts.ECharts | null = null

function render() {
  if (!chart) return
  const s = props.samples
  const times = s.map((x) => new Date(x.ts).toLocaleTimeString('zh-CN', { hour12: false }))
  chart.setOption({
    tooltip: { trigger: 'axis' },
    legend: { data: ['CPU %', '内存 %', '入站 kbps', '出站 kbps', 'load1'] },
    grid: { left: 50, right: 20, top: 36, bottom: 28 },
    xAxis: { type: 'category', data: times },
    yAxis: [
      { type: 'value', name: '% / kbps', max: 100 },
      { type: 'value', name: 'load', splitLine: { show: false } }
    ],
    series: [
      { name: 'CPU %', type: 'line', showSymbol: false, data: s.map((x) => +x.cpu_percent.toFixed(1)), areaStyle: { opacity: 0.15 } },
      { name: '内存 %', type: 'line', showSymbol: false, data: s.map((x) => x.mem_total_mb ? +(x.mem_used_mb / x.mem_total_mb * 100).toFixed(1) : 0), areaStyle: { opacity: 0.15 } },
      { name: '入站 kbps', type: 'line', showSymbol: false, data: s.map((x) => +x.rx_kbps.toFixed(1)) },
      { name: '出站 kbps', type: 'line', showSymbol: false, data: s.map((x) => +x.tx_kbps.toFixed(1)) },
      { name: 'load1', type: 'line', yAxisIndex: 1, showSymbol: false, data: s.map((x) => +x.load1.toFixed(2)), lineStyle: { type: 'dashed' } }
    ]
  })
}

onMounted(() => {
  chart = echarts.init(chartEl.value!)
  render()
  window.addEventListener('resize', resize)
})
const resize = () => chart?.resize()
onBeforeUnmount(() => {
  window.removeEventListener('resize', resize)
  chart?.dispose()
})
watch(() => props.samples, render, { deep: true })
</script>
