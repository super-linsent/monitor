<template>
  <el-card>
    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:12px">
      <h3 style="margin:0">AI 排查会话</h3>
      <el-button v-perm="'ai:use'" type="primary" @click="newVisible = true">新建会话</el-button>
    </div>

    <el-table :data="sessions">
      <el-table-column prop="id" label="ID" width="60" />
      <el-table-column prop="title" label="标题" min-width="160" />
      <el-table-column prop="device_name" label="设备" min-width="140" />
      <el-table-column prop="mode" label="模式" width="100">
        <template #default="{ row }">{{ row.mode === 'auto' ? '完全自主' : '确认后执行' }}</template>
      </el-table-column>
      <el-table-column prop="status" label="状态" width="90">
        <template #default="{ row }">
          <el-tag :type="{ active: 'success', paused: 'warning', ended: 'info' }[row.status] || 'info'">
            {{ { active: '进行中', paused: '已暂停', ended: '已结束' }[row.status] || row.status }}
          </el-tag>
        </template>
      </el-table-column>
      <el-table-column prop="created_at" label="创建时间" width="170" />
      <el-table-column label="操作" width="260">
        <template #default="{ row }">
          <el-button size="small" @click="viewMessages(row)">查看记录</el-button>
          <el-button v-perm="'report:export'" size="small" type="primary" @click="exportReport(row)">导出报告</el-button>
          <el-button v-perm="'ai:use'" size="small" type="danger" :disabled="row.status === 'ended'" @click="end(row)">结束</el-button>
        </template>
      </el-table-column>
    </el-table>
  </el-card>

  <el-dialog v-model="newVisible" title="新建排查会话" width="420px">
    <el-form label-width="100px">
      <el-form-item label="目标设备">
        <el-select v-model="newDeviceId" style="width:100%">
          <el-option v-for="d in devices" :key="d.id" :value="d.id" :label="`${d.name} (${d.host})`" />
        </el-select>
      </el-form-item>
      <el-form-item label="执行模式">
        <el-radio-group v-model="newMode">
          <el-radio value="confirm">计划确认后执行</el-radio>
          <el-radio value="auto">完全自主（写操作仍需审批的除外）</el-radio>
        </el-radio-group>
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="newVisible = false">取消</el-button>
      <el-button type="primary" @click="createSession">创建</el-button>
    </template>
  </el-dialog>

  <el-drawer v-model="msgVisible" :title="`会话记录 #${viewId}`" size="55%">
    <template v-for="(m, i) in msgs" :key="i">
      <div style="margin-bottom:10px">
        <el-tag size="small">{{ roleLabel(m.role) }}</el-tag>
        <pre style="white-space:pre-wrap;background:#f5f7fa;padding:8px;border-radius:4px;margin-top:4px;font-size:12px">{{ pretty(m.content) }}</pre>
      </div>
    </template>
  </el-drawer>
</template>

<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { listAiSessions, createAiSession, endAiSession, getAiMessages, listDevices } from '../api'

const sessions = ref<any[]>([])
const devices = ref<any[]>([])
const newVisible = ref(false)
const newDeviceId = ref<number | null>(null)
const newMode = ref('confirm')
const msgVisible = ref(false)
const msgs = ref<any[]>([])
const viewId = ref(0)

const roleLabel = (r: string) => ({ user: '用户', assistant: 'AI', plan: '计划', command: '命令', output: '输出', conclusion: '结论', system: '系统' }[r] || r)
const pretty = (s: string) => {
  try { return JSON.stringify(JSON.parse(s), null, 2) } catch { return s }
}

async function load() {
  const data: any = await listAiSessions()
  sessions.value = data.items
}
async function createSession() {
  if (!newDeviceId.value) { ElMessage.warning('请选择设备'); return }
  await createAiSession(newDeviceId.value, newMode.value)
  ElMessage.success('已创建，可在设备监控页使用')
  newVisible.value = false
  await load()
}
async function viewMessages(row: any) {
  viewId.value = row.id
  const data: any = await getAiMessages(row.id)
  msgs.value = data.items
  msgVisible.value = true
}
function exportReport(row: any) {
  const a = document.createElement('a')
  a.href = `/api/ai/sessions/${row.id}/report?include_full_output=true&token=${localStorage.getItem('token')}`
  a.download = `report-session-${row.id}.md`
  a.click()
}
async function end(row: any) {
  await endAiSession(row.id)
  await load()
}

onMounted(async () => {
  await load()
  const d: any = await listDevices()
  devices.value = d.items
})
</script>
