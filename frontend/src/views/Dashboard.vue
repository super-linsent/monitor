<template>
  <div>
    <el-card>
      <div style="display:flex;justify-content:space-between;align-items:center">
        <h3 style="margin:0">设备连通状态总览</h3>
        <div>
          <el-button v-perm="'network:probe'" type="primary" :loading="probing" @click="onProbeAll">一键探测全部</el-button>
          <el-button v-perm="'network:probe'" :loading="probing" @click="onProbeSelected">探测选中</el-button>
        </div>
      </div>
      <el-table :data="devices" style="width:100%;margin-top:12px" @selection-change="(v: any[]) => selected = v">
        <el-table-column type="selection" width="45" />
        <el-table-column prop="name" label="设备名称" min-width="140" />
        <el-table-column prop="host" label="主机地址" min-width="140" />
        <el-table-column prop="ssh_port" label="SSH 端口" width="90" />
        <el-table-column prop="group_name" label="分组" width="110" />
        <el-table-column prop="os_type" label="操作系统" width="110">
          <template #default="{ row }">
            <el-tag :type="osTagType(row.os_type)">{{ osLabel(row.os_type) }}</el-tag>
          </template>
        </el-table-column>
        <el-table-column prop="status" label="状态" width="110">
          <template #default="{ row }">
            <el-tag :type="statusTagType(row.status)" effect="dark">{{ statusLabel(row.status) }}</el-tag>
          </template>
        </el-table-column>
        <el-table-column label="操作" width="200">
          <template #default="{ row }">
            <el-button size="small" type="primary" link @click="$router.push(`/monitor/${row.id}`)">进入监控</el-button>
            <el-button v-perm="'network:probe'" size="small" link @click="probeOne(row)">探测</el-button>
          </template>
        </el-table-column>
      </el-table>
    </el-card>

    <el-card style="margin-top:16px">
      <h3 style="margin:0 0 12px">分组/区域可达性</h3>
      <el-table :data="groupRows" style="width:100%">
        <el-table-column prop="group" label="分组" width="160" />
        <el-table-column label="在线" width="90"><template #default="{ row }"><span style="color:#67c23a">{{ row.online }}</span></template></el-table-column>
        <el-table-column label="离线" width="90"><template #default="{ row }"><span style="color:#f56c6c">{{ row.offline }}</span></template></el-table-column>
        <el-table-column label="认证失败" width="100"><template #default="{ row }"><span style="color:#e6a23c">{{ row.auth_failed }}</span></template></el-table-column>
        <el-table-column label="未知" width="90"><template #default="{ row }">{{ row.unknown }}</template></el-table-column>
        <el-table-column label="总数" width="90"><template #default="{ row }">{{ row.total }}</template></el-table-column>
        <el-table-column label="可达率">
          <template #default="{ row }">
            <el-progress :percentage="row.total ? Math.round(row.online / row.total * 100) : 0" />
          </template>
        </el-table-column>
      </el-table>
    </el-card>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { listDevices, probeNetwork, groupView } from '../api'

const devices = ref<any[]>([])
const selected = ref<any[]>([])
const probing = ref(false)
const groups = ref<any>({})

const groupRows = computed(() =>
  Object.entries(groups.value).map(([group, v]: any) => ({ group, ...v }))
)

const statusLabel = (s: string) => ({ online: '在线', offline: '离线', auth_failed: '认证失败', unknown: '未知' }[s] || '未知')
const statusTagType = (s: string) => ({ online: 'success', offline: 'danger', auth_failed: 'warning', unknown: 'info' }[s] || 'info')
const osLabel = (s: string) => ({ linux: 'Linux', other: '非 Linux', unknown: '未识别' }[s] || '未识别')
const osTagType = (s: string) => ({ linux: 'success', other: 'warning', unknown: 'info' }[s] || 'info')

async function load() {
  const data: any = await listDevices()
  devices.value = data.items
  const g: any = await groupView()
  groups.value = g.groups
}

async function onProbeAll() {
  probing.value = true
  try {
    await probeNetwork()
    await load()
    ElMessage.success('探测完成')
  } finally { probing.value = false }
}
async function onProbeSelected() {
  if (!selected.value.length) { ElMessage.warning('请先勾选设备'); return }
  probing.value = true
  try {
    await probeNetwork(selected.value.map((d) => d.id))
    await load()
    ElMessage.success('探测完成')
  } finally { probing.value = false }
}
async function probeOne(row: any) {
  await probeNetwork([row.id])
  await load()
}

onMounted(load)
</script>
