<template>
  <el-card>
    <div style="display:flex;gap:12px;align-items:center;margin-bottom:12px;flex-wrap:wrap">
      <el-select v-model="query.device_id" placeholder="设备" clearable style="width:200px" @change="load">
        <el-option v-for="d in devices" :key="d.id" :value="d.id" :label="d.name" />
      </el-select>
      <el-select v-model="query.session_id" placeholder="AI 会话" clearable style="width:180px" @change="load">
        <el-option v-for="s in sessions" :key="s.id" :value="s.id" :label="`#${s.id} ${s.title}`" />
      </el-select>
      <el-date-picker v-model="range" type="daterange" start-placeholder="开始日期" end-placeholder="结束日期"
                      style="width:260px" value-format="YYYY-MM-DD" @change="load" />
      <el-input v-model="query.action" placeholder="操作类型，如 ai.command" style="width:200px" clearable @change="load" />
      <el-button @click="load">查询</el-button>
    </div>

    <el-table :data="items" size="small">
      <el-table-column prop="id" label="ID" width="70" />
      <el-table-column prop="created_at" label="时间" width="170" />
      <el-table-column prop="username" label="用户" width="100" />
      <el-table-column prop="action" label="操作" width="180" />
      <el-table-column prop="target" label="目标" min-width="160" show-overflow-tooltip />
      <el-table-column prop="result" label="结果" width="100" />
      <el-table-column prop="detail" label="详情" min-width="220" show-overflow-tooltip />
    </el-table>

    <el-pagination style="margin-top:12px;justify-content:flex-end"
      v-model:current-page="page" :page-size="query.size" :total="total"
      layout="total, prev, pager, next" @current-change="load" />
  </el-card>
</template>

<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { listAudit, listDevices, listAiSessions } from '../api'

const devices = ref<any[]>([])
const sessions = ref<any[]>([])
const items = ref<any[]>([])
const total = ref(0)
const page = ref(1)
const range = ref<string[] | null>(null)
const query = reactive<any>({ device_id: null, session_id: null, action: '', size: 20 })

async function load() {
  const params: any = {
    device_id: query.device_id || undefined,
    session_id: query.session_id || undefined,
    action: query.action || undefined,
    page: page.value, size: query.size,
    start: range.value?.[0], end: range.value?.[1]
  }
  const data: any = await listAudit(params)
  items.value = data.items
  total.value = data.total
}

onMounted(async () => {
  await load()
  const d: any = await listDevices()
  devices.value = d.items
  const s: any = await listAiSessions()
  sessions.value = s.items
})
</script>
