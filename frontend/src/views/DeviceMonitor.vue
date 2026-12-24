<template>
  <div>
    <div style="display:flex;align-items:center;gap:12px;margin-bottom:12px">
      <el-button @click="$router.push('/dashboard')">← 返回</el-button>
      <h3 style="margin:0">设备实时监控{{ device ? ` - ${device.name} (${device.host})` : '' }}</h3>
      <el-tag :type="deviceStatusTag(device?.status)" effect="dark">{{ deviceStatusLabel(device?.status) }}</el-tag>
      <el-tag v-if="device?.collect_mode === 'snmp'" type="info" size="small">
        SNMP {{ device?.snmp_version === 'v3' ? 'v3' : 'v2c' }}
      </el-tag>
      <el-tag v-if="device?.collect_mode === 'snmp' && device?.snmp_template_key" type="warning" size="small">
        SNMP 模板: {{ device.snmp_template_key }}
      </el-tag>
      <span style="flex:1" />
      <span>刷新间隔:</span>
      <el-select v-model="intervalSecs" style="width:100px" @change="reconnectMetrics">
        <el-option label="1s" :value="1" /><el-option label="3s" :value="3" />
        <el-option label="5s" :value="5" /><el-option label="10s" :value="10" />
      </el-select>
    </div>

    <el-alert v-if="deviceDisconnected" type="warning" :closable="false" style="margin-bottom:12px"
              :title="`${device?.collect_mode === 'snmp' ? 'SNMP' : 'SSH'} 采集连接中断，监控数据暂停更新`"
              description="恢复连接后将自动继续采集并撤销此提示，无需刷新页面" />

    <!-- OV-01 实时指标 -->
    <el-row :gutter="12">
      <el-col :span="6" v-for="card in cards" :key="card.label">
        <el-card shadow="never">
          <div class="metric-label">{{ card.label }}</div>
          <div class="metric-value">{{ card.value }}</div>
          <el-progress :percentage="card.percent" :color="card.color" v-if="card.percent !== undefined" />
          <div class="metric-sub">{{ card.sub }}</div>
        </el-card>
      </el-col>
    </el-row>

    <!-- 趋势图 + 磁盘使用率 -->
    <el-row :gutter="12" style="margin-top:14px">
      <el-col :span="16">
        <el-card shadow="never">
          <template #header>
            <div style="display:flex;justify-content:space-between">
              <span>历史趋势</span>
              <el-radio-group v-model="rangeSecs" size="small" @change="loadHistory">
                <el-radio-button :value="300">5 分钟</el-radio-button>
                <el-radio-button :value="900">15 分钟</el-radio-button>
                <el-radio-button :value="3600">1 小时</el-radio-button>
              </el-radio-group>
            </div>
          </template>
          <MetricCharts :samples="samples" />
        </el-card>
      </el-col>

      <el-col :span="8">
        <el-card shadow="never">
          <template #header>磁盘使用率（按挂载点）</template>
          <el-empty v-if="diskUnsupported || !diskRows.length" :description="diskUnsupported ? '当前模板未采集磁盘分区' : '暂无磁盘数据'" :image-size="60" />
          <el-table v-else :data="diskRows" size="small">
            <el-table-column prop="mount" label="挂载点" width="150" />
            <el-table-column label="已用 / 总量">
              <template #default="{ row }">{{ fmtMb(row.used_mb) }} / {{ fmtMb(row.total_mb) }}</template>
            </el-table-column>
            <el-table-column label="使用率">
              <template #default="{ row }">
                <el-progress :percentage="+row.percent.toFixed(1)"
                             :color="row.percent > 90 ? '#f56c6c' : row.percent > 75 ? '#e6a23c' : '#67c23a'" />
              </template>
            </el-table-column>
          </el-table>
        </el-card>
      </el-col>
    </el-row>

    <!-- SSH 终端（左）+ AI 助手（右），撑满整页宽度 -->
    <el-row :gutter="12" style="margin-top:14px">
      <el-col :span="12">
        <el-card shadow="never" body-style="padding:10px">
          <template #header>
            <div style="display:flex;justify-content:space-between;align-items:center">
              <span>SSH 终端</span>
              <el-button v-perm="'ssh:connect'" size="small" type="primary" @click="openTerminal = !openTerminal">
                {{ openTerminal ? '收起' : 'SSH 登录' }}
              </el-button>
            </div>
          </template>
          <!-- SS-02 首次登录弹窗由 DeviceMonitor 处理 -->
          <SshTerminal v-if="openTerminal && credsReady" :device-id="deviceId" :creds-ready="credsReady" height="480px" />
          <el-empty v-else-if="!credsReady" description="设备尚未配置 SSH 凭据"
                    ><el-button v-perm="'device:credential'" type="primary" @click="setupCredential">配置凭据</el-button></el-empty>
          <el-empty v-else description="点击「SSH 登录」打开终端" />
        </el-card>
      </el-col>

      <el-col :span="12">
        <el-card shadow="never" body-style="padding:10px" class="ai-card">
          <template #header>
            <div style="display:flex;justify-content:space-between;align-items:center">
              <span>AI 助手</span>
              <el-tag v-if="aiSessionId" type="success" size="small">会话 #{{ aiSessionId }}</el-tag>
            </div>
          </template>
          <AiPanel v-if="aiSessionId" :session-id="aiSessionId" :device-id="deviceId" />
          <el-empty v-else description="创建 AI 排查会话（先输入问题描述，AI 给出计划，确认后逐步执行）">
            <el-button v-perm="'ai:use'" type="success" :loading="creatingAi" @click="createSession()">
              创建排查会话
            </el-button>
          </el-empty>
        </el-card>
      </el-col>
    </el-row>

    <!-- 凭据配置弹窗 -->
    <el-dialog v-model="credVisible" title="配置 SSH 凭据" width="480px">
      <el-form :model="credForm" label-width="100px">
        <el-form-item label="认证方式">
          <el-radio-group v-model="credForm.auth_type">
            <el-radio value="password">密码</el-radio><el-radio value="key">私钥</el-radio>
          </el-radio-group>
        </el-form-item>
        <el-form-item label="用户名" required><el-input v-model="credForm.username" /></el-form-item>
        <el-form-item v-if="credForm.auth_type === 'password'" label="密码" required>
          <el-input v-model="credForm.password" type="password" show-password />
        </el-form-item>
        <el-form-item v-else label="私钥" required>
          <el-input v-model="credForm.private_key" type="textarea" :rows="5" />
        </el-form-item>
        <el-form-item label="保存凭据">
          <el-checkbox v-model="credForm.save">保存到设备（下次自动登录）</el-checkbox>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="credVisible = false">取消</el-button>
        <el-button type="primary" @click="saveCred">保存</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import { listDevices, metricsHistory, getCredential, saveCredential, createAiSession } from '../api'
import { wsUrl } from '../api'
import type { Sample } from '../types'
import MetricCharts from '../components/MetricCharts.vue'
import SshTerminal from '../components/SshTerminal.vue'
import AiPanel from '../components/AiPanel.vue'

const route = useRoute()
const deviceId = +route.params.id

const device = ref<any>(null)
const samples = ref<Sample[]>([])
const rangeSecs = ref(900)
const intervalSecs = ref(3)
const deviceDisconnected = ref(false)   // 采集连接断开（SSH/SNMP 请求失败，等恢复）

let ws: WebSocket | null = null
let reconnectTimer: number | null = null
let reconnectAttempts = 0
let manualClose = false
const openTerminal = ref(false)
const credsReady = ref(false)
const aiSessionId = ref<number | null>(null)
const creatingAi = ref(false)

const deviceStatusLabel = (s?: string) => ({ online: '在线', offline: '离线', auth_failed: '认证失败', unknown: '未知' }[s || 'unknown'] || '未知')
const deviceStatusTag = (s?: string) => ({ online: 'success', offline: 'danger', auth_failed: 'warning', unknown: 'info' }[s || 'unknown'] || 'info')
const fmtMb = (mb: number) => mb >= 1024 ? `${(mb / 1024).toFixed(1)}GB` : `${mb.toFixed(0)}MB`
const uptimeText = (secs: number) => {
  const d = Math.floor(secs / 86400), h = Math.floor(secs % 86400 / 3600), m = Math.floor(secs % 3600 / 60)
  return d > 0 ? `${d}天${h}小时` : `${h}小时${m}分`
}

const last = computed<Sample | null>(() => samples.value[samples.value.length - 1] || null)
const diskRows = computed(() => last.value?.disk_usage || [])
const diskUnsupported = computed(() => (last.value?.unsupported || []).includes('disk'))

const cards = computed(() => {
  const s = last.value
  if (!s) return []
  const uns = s.unsupported || []
  const noCpu = uns.includes('cpu'), noMem = uns.includes('memory'), noLoad = uns.includes('load'),
    noDisk = uns.includes('disk'), noNet = uns.includes('net'), noUp = uns.includes('uptime')
  return [
    { label: 'CPU 使用率', value: noCpu ? '—' : `${s.cpu_percent.toFixed(1)}%`, percent: noCpu ? undefined : +s.cpu_percent.toFixed(1), color: '#409eff',
      sub: noCpu ? '当前模板未采集 CPU' : (noLoad ? '负载 —' : `负载 ${s.load1.toFixed(2)} / ${s.load5.toFixed(2)} / ${s.load15.toFixed(2)}`) },
    { label: '内存使用率', value: noMem ? '—' : `${fmtMb(s.mem_used_mb)} / ${fmtMb(s.mem_total_mb)}`,
      percent: noMem || !s.mem_total_mb ? undefined : +(s.mem_used_mb / s.mem_total_mb * 100).toFixed(1), color: '#67c23a',
      sub: noMem ? '当前模板未采集内存' : `Swap ${fmtMb(s.swap_used_mb)} / ${fmtMb(s.swap_total_mb)}` },
    { label: '网络吞吐', value: noNet ? '—' : `↓${s.rx_kbps.toFixed(0)} kbps ↑${s.tx_kbps.toFixed(0)} kbps`, sub: noNet ? '当前模板未采集网卡' : '' },
    { label: '运行时长', value: noUp ? '—' : uptimeText(s.uptime_secs), sub: s.os_pretty }
  ]
})

async function loadDevice() {
  const data: any = await listDevices()
  device.value = data.items.find((d: any) => d.id === deviceId)
  const c: any = await getCredential(deviceId)
  credsReady.value = !!c.has_credential
}

async function loadHistory() {
  const data: any = await metricsHistory(deviceId, rangeSecs.value)
  samples.value = data.samples
}

function reconnectMetrics() {
  connectMetrics()
}

function connectMetrics() {
  if (ws) {
    manualClose = true
    ws.onclose = null
    ws.close()
    ws = null
  }
  manualClose = false

  ws = new WebSocket(wsUrl(`/ws/metrics?devices=${deviceId}`))
  ws.onopen = () => {
    // 重连成功：复位重试计数，并补齐断线期间错过的数据
    reconnectAttempts = 0
    loadHistory()
  }
  ws.onmessage = (ev) => {
    try {
      const m = JSON.parse(ev.data)
      if (m.type === 'metrics' && m.device_id === deviceId) {
        // 收到数据 = 采集已恢复，撤掉设备断开提示
        deviceDisconnected.value = false
        samples.value.push(m.sample)
        // 前端只保留当前窗口数据量
        if (samples.value.length > 1300) samples.value.shift()
      } else if (m.type === 'device_status' && m.device_id === deviceId) {
        deviceDisconnected.value = m.status === 'disconnected'
        // 同步设备状态标签，避免「在线标签 + 断开提示」互相矛盾
        if (device.value && m.status) device.value.status = m.status
      }
    } catch { /* ignore */ }
  }
  ws.onclose = () => {
    if (manualClose) return
    // 通道断开静默重连，不打扰用户；提示只由采集状态（SNMP/SSH 请求是否成功）驱动
    scheduleReconnect()
  }
  ws.onerror = () => { /* 交给 onclose 统一处理重连 */ }
}

function scheduleReconnect() {
  if (reconnectTimer) return
  reconnectAttempts++
  // 3s 起步，每次翻倍，最长 15s
  const delay = Math.min(3000 * reconnectAttempts, 15000)
  reconnectTimer = window.setTimeout(() => {
    reconnectTimer = null
    connectMetrics()
  }, delay)
}

async function setupCredential() { credVisible.value = true }
const credVisible = ref(false)
const credForm = reactive<any>({ auth_type: 'password', username: '', password: '', private_key: '', save: true })
async function saveCred() {
  await saveCredential(deviceId, credForm)
  credsReady.value = true
  credVisible.value = false
  openTerminal.value = true
  ElMessage.success('凭据已保存，正在打开终端')
}

async function createSession() {
  creatingAi.value = true
  try {
    const data: any = await createAiSession(deviceId, 'confirm')
    aiSessionId.value = data.id
  } finally { creatingAi.value = false }
}

onMounted(() => { loadDevice(); loadHistory(); connectMetrics() })
onBeforeUnmount(() => {
  manualClose = true
  if (reconnectTimer) clearTimeout(reconnectTimer)
  ws?.close()
})
watch(intervalSecs, reconnectMetrics)
</script>

<style scoped>
.metric-label { color: #909399; font-size: 13px; }
.metric-value { font-size: 20px; font-weight: 600; margin: 6px 0; }
.metric-sub { color: #909399; font-size: 12px; margin-top: 6px; }
</style>
