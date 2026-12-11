<template>
  <div>
    <!-- 放大时的背景遮罩 -->
    <div v-if="maximized" class="term-mask" @click="maximized = false" />
    <div class="term-wrap" :class="{ maximized }">
      <div class="term-bar">
        <el-tag :type="connected ? 'success' : 'danger'" size="small">{{ connected ? '已连接' : '未连接' }}</el-tag>
        <span style="flex:1" />
        <el-button size="small" @click="toggleSearch">搜索</el-button>
        <el-button size="small" @click="fit">自适应</el-button>
        <el-button size="small" @click="clear">清屏</el-button>
        <el-button size="small" :type="maximized ? 'warning' : 'primary'" @click="toggleMax">
          {{ maximized ? '还原' : '放大' }}
        </el-button>
        <el-button v-if="maximized" size="small" type="danger" @click="maximized = false">关闭</el-button>
      </div>
      <div v-show="searchVisible" class="term-search">
        <el-input v-model="searchText" size="small" placeholder="搜索终端内容" @keyup.enter="doSearch(true)" />
        <el-button size="small" @click="doSearch(true)">↓</el-button>
        <el-button size="small" @click="doSearch(false)">↑</el-button>
      </div>
      <div ref="termEl" class="term-el" :style="{ height: maximized ? '' : (props.height || '380px') }" />
    </div>
  </div>
</template>

<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Terminal } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'
import { SearchAddon } from '@xterm/addon-search'
import '@xterm/xterm/css/xterm.css'
import { wsUrl } from '../api'

const props = defineProps<{ deviceId: number; credsReady: boolean; height?: string }>()

const termEl = ref<HTMLElement>()
const connected = ref(false)
const searchVisible = ref(false)
const searchText = ref('')
const maximized = ref(false)

function toggleMax() {
  maximized.value = !maximized.value
}

// 放大/还原后容器尺寸变化，重新适配行列数并通知远端
watch(maximized, () => {
  nextTick(() => setTimeout(fit, 60))
})

let term: Terminal | null = null
let fitAddon: FitAddon | null = null
let searchAddon: SearchAddon | null = null
let ws: WebSocket | null = null
let reconnectTimer: number | null = null

function connect() {
  if (ws) { ws.onclose = null; ws.close(); ws = null }
  term?.writeln(`\r\n\x1b[33m[正在连接设备...]\x1b[0m`)
  ws = new WebSocket(wsUrl(`/ws/terminal/${props.deviceId}`))

  ws.onopen = () => {
    connected.value = true
    term?.writeln(`\r\n\x1b[32m[连接成功]\x1b[0m`)
    fit()
  }
  ws.onmessage = (ev) => {
    if (typeof ev.data === 'string') {
      try {
        const v = JSON.parse(ev.data)
        if (v.type === 'closed') {
          term?.writeln(`\r\n\x1b[31m[${v.message}，自动重连中...]\x1b[0m`)
          connected.value = false
          scheduleReconnect()
          return
        }
        // AI 执行命令：模拟逐字输入 + 输出回显
        if (v.type === 'ai_type') return handleAiType(v)
        if (v.type === 'ai_exec_output') return handleAiOutput(v)
      } catch { /* not json */ }
      return
    }
    // 二进制：SSH 输出
    ev.data.text().then((t: string) => term?.write(t))
  }
  ws.onclose = () => {
    connected.value = false
    scheduleReconnect()
  }
  ws.onerror = () => {
    term?.writeln(`\r\n\x1b[31m[连接失败：请检查设备凭据与网络]\x1b[0m`)
  }
}

function scheduleReconnect() {
  if (reconnectTimer) return
  reconnectTimer = window.setTimeout(() => {
    reconnectTimer = null
    connect()
  }, 3000)
}

onMounted(() => {
  term = new Terminal({
    fontFamily: 'Consolas, "Courier New", monospace',
    fontSize: 14,
    cursorBlink: true,
    theme: { background: '#1e1e1e' }
  })
  fitAddon = new FitAddon()
  searchAddon = new SearchAddon()
  term.loadAddon(fitAddon)
  term.loadAddon(searchAddon)
  term.open(termEl.value!)
  fit()
  term.onData((d) => ws?.send(JSON.stringify({ type: 'input', data: d })))
  term.onResize(({ cols, rows }) =>
    ws?.send(JSON.stringify({ type: 'resize', cols, rows })))
  window.addEventListener('resize', fit)
  connect()
})

function fit() {
  fitAddon?.fit()
  const { cols, rows } = term!
  ws?.send(JSON.stringify({ type: 'resize', cols, rows }))
}
function toggleSearch() { searchVisible.value = !searchVisible.value }
function doSearch(forward: boolean) {
  if (!searchText.value) return
  forward ? searchAddon?.findNext(searchText.value) : searchAddon?.findPrevious(searchText.value)
}
function clear() { term?.clear() }

// ===== AI 命令回显（逐字输入动画 + 输出） =====
let aiQueue: Promise<void> = Promise.resolve()

function handleAiType(v: any) {
  aiQueue = aiQueue.then(async () => {
    if (!term) return
    const who = v.username || 'AI'
    // 开启新行，青色标注执行者
    term.write(`\r\n\x1b[96m[${who} 正在执行命令]\x1b[0m\r\n`)
    // 逐字输入命令（浅黄色），模拟自动打字
    const cmd: string = v.command || ''
    for (const ch of cmd) {
      term.write(`\x1b[93m${ch.replace(/\r?\n/, '\r\n')}\x1b[0m`)
      await new Promise(r => setTimeout(r, 28))
    }
  })
}

function handleAiOutput(v: any) {
  aiQueue = aiQueue.then(() => {
    if (!term) return
    const out: string = v.output || ''
    if (out) {
      // 输出（灰色），换行规范化
      term.write('\x1b[90m' + out.replace(/\r?\n/g, '\r\n') + '\x1b[0m')
    }
    const tail = v.exit_code === 0 || v.exit_code === '0'
      ? `\r\n\x1b[90m[AI 命令执行完成，退出码 ${v.exit_code}]\x1b[0m\r\n`
      : `\r\n\x1b[31m[AI 命令执行失败，退出码 ${v.exit_code}]\x1b[0m\r\n`
    term.write(tail)
  })
}

onBeforeUnmount(() => {
  if (reconnectTimer) clearTimeout(reconnectTimer)
  ws?.close()
  term?.dispose()
  window.removeEventListener('resize', fit)
})
</script>

<style scoped>
.term-wrap { background: #1e1e1e; border-radius: 6px; padding: 8px; }
.term-wrap.maximized {
  position: fixed;
  left: 50%;
  top: 50%;
  transform: translate(-50%, -50%);
  width: 88vw;
  height: 86vh;
  z-index: 1995;
  box-shadow: 0 12px 48px rgba(0, 0, 0, 0.45);
  border: 1px solid var(--el-border-color, #dcdfe6);
}
.term-mask {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.5);
  z-index: 1985;
}
.term-bar { display: flex; gap: 8px; align-items: center; margin-bottom: 6px; }
.term-search { display: flex; gap: 6px; margin-bottom: 6px; }
.term-el { height: 380px; }
.term-wrap.maximized .term-el { height: calc(86vh - 74px); }
</style>
