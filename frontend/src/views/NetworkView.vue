<template>
  <div>
    <!-- ============ 本机 IP 管理（部署机自身，仅 Linux 生效） ============ -->
    <el-card style="margin-bottom:16px">
      <template #header>
        <div style="display:flex;gap:10px;align-items:center">
          <span>本机 IP 管理</span>
          <el-tag :type="local.supported ? 'success' : 'warning'" size="small">
            {{ local.supported ? `部署平台：Linux，IP 管理生效` : `部署平台：非 Linux（${local.os}），IP 管理不生效` }}
          </el-tag>
          <span style="flex:1" />
          <el-button v-perm="'ip:manage'" size="small" @click="loadLocal">刷新网口</el-button>
          <el-button v-perm="'ip:manage'" size="small" type="primary" :disabled="!local.supported" @click="reloadLocal">
            重新加载（收敛）
          </el-button>
        </div>
      </template>

      <!-- 非 Linux 平台提示 -->
      <el-alert v-if="!local.supported" type="warning" :closable="false"
                :title="local.notice || '监控系统部署在非 Linux 平台，本机 IP 管理不生效'"
                description="保存的 IP 配置仅入库持久化，不会执行任何网络命令；将监控系统部署到 Linux 后，配置可直接下发与收敛。"
                style="margin-bottom:12px" />

      <template v-if="local.supported">
        <el-alert type="info" :closable="false"
                  title="以下 IP 均为「临时地址」：通过 ip addr add 在本机即时下发，重启后失效，不写入网络持久化配置。"
                  style="margin-bottom:12px" />
      </template>

      <h4>本机网口</h4>
      <el-table :data="local.interfaces" size="small" style="margin-bottom:16px">
        <el-table-column prop="name" label="网口" width="140" />
        <el-table-column label="状态" width="80">
          <template #default="{ row }"><el-tag :type="row.up ? 'success' : 'info'" size="small">{{ row.up ? 'UP' : 'DOWN' }}</el-tag></template>
        </el-table-column>
        <el-table-column prop="mac" label="MAC" width="180" />
        <el-table-column label="当前地址">
          <template #default="{ row }">{{ row.addresses.join(', ') || '-' }}</template>
        </el-table-column>
        <el-table-column label="操作" width="110">
          <template #default="{ row }">
            <el-button v-perm="'ip:manage'" size="small" :disabled="!local.supported" @click="openAdd(row)">配置 IP</el-button>
          </template>
        </el-table-column>
      </el-table>

      <h4>已保存 IP 配置（本机）</h4>
      <el-table :data="localConfigs" size="small">
        <el-table-column prop="iface" label="网口" width="120" />
        <el-table-column label="地址" min-width="160">
          <template #default="{ row }">{{ row.ip }}/{{ row.prefix }}</template>
        </el-table-column>
        <el-table-column prop="family" label="协议" width="70">
          <template #default="{ row }">IPv{{ row.family }}</template>
        </el-table-column>
        <el-table-column prop="remark" label="备注" min-width="140" />
        <el-table-column prop="created_at" label="创建时间" width="160" />
        <el-table-column label="操作" width="230">
          <template #default="{ row }">
            <el-button v-perm="'ip:manage'" size="small" type="primary" :disabled="!local.supported" @click="applyLocal(row)">即时下发</el-button>
            <el-button v-perm="'ip:delete'" size="small" type="danger" @click="removeLocal(row)">删除</el-button>
          </template>
        </el-table-column>
      </el-table>
    </el-card>

    <!-- ============ 被管设备网口信息（只读查看） ============ -->
    <el-card>
      <template #header>
        <div style="display:flex;gap:12px;align-items:center">
          <span>设备网口信息</span>
          <el-tag type="info" size="small">只读查看</el-tag>
          <span style="flex:1" />
          <el-select v-model="deviceId" placeholder="选择 Linux 设备" style="width:260px"
                     @change="loadDeviceIfaces">
            <el-option v-for="d in devices" :key="d.id" :value="d.id"
                       :label="`${d.name} (${d.host})`" :disabled="d.os_type !== 'linux'" />
          </el-select>
          <el-button v-perm="'ip:manage'" :disabled="!deviceId" @click="loadDeviceIfaces">获取网口列表</el-button>
        </div>
      </template>

      <el-alert v-if="deviceId && !canView" type="warning" :closable="false"
                :title="blockReason" style="margin-bottom:12px" />

      <el-table v-if="deviceId && canView" :data="deviceIfaces" size="small">
        <el-table-column prop="name" label="网口" width="140" />
        <el-table-column label="状态" width="80">
          <template #default="{ row }"><el-tag :type="row.up ? 'success' : 'info'" size="small">{{ row.up ? 'UP' : 'DOWN' }}</el-tag></template>
        </el-table-column>
        <el-table-column prop="mac" label="MAC" width="180" />
        <el-table-column label="当前地址">
          <template #default="{ row }">{{ row.addresses.join(', ') || '-' }}</template>
        </el-table-column>
      </el-table>
      <el-empty v-else description="选择设备后查看其网口与地址信息（仅 Linux 设备）" :image-size="60" />
    </el-card>

    <!-- IP 配置表单（本机） -->
    <el-dialog v-model="addVisible" :title="`配置临时 IP - ${targetIface?.name || ''}（本机）`" width="440px">
      <el-form :model="addForm" label-width="110px">
        <el-form-item label="IP 地址" required>
          <el-input v-model="addForm.ip" placeholder="如 192.168.10.50 或 IPv6 地址" />
        </el-form-item>
        <el-form-item label="子网前缀" required>
          <el-input-number v-model="addForm.prefix" :min="0" :max="128" />
        </el-form-item>
        <el-form-item label="备注"><el-input v-model="addForm.remark" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="addVisible = false">取消</el-button>
        <el-button type="primary" @click="saveAdd">保存</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import {
  listDevices, getInterfaces,
  getLocalNetwork, listLocalIpConfigs, addLocalIpConfig,
  applyLocalIpConfig, deleteLocalIpConfig, reloadLocalIpConfigs
} from '../api'
import type { IfaceInfo } from '../types'

// ---------- 本机 IP 管理 ----------
const local = reactive<{ supported: boolean; os: string; interfaces: IfaceInfo[]; notice: string }>({
  supported: false, os: '', interfaces: [], notice: ''
})
const localConfigs = ref<any[]>([])
const addVisible = ref(false)
const targetIface = ref<IfaceInfo | null>(null)
const addForm = reactive({ ip: '', prefix: 24, remark: '' })

async function loadLocal() {
  try {
    const data: any = await getLocalNetwork()
    local.supported = data.supported
    local.os = data.os
    local.interfaces = data.interfaces
    local.notice = data.notice
  } catch { /* 错误由拦截器提示 */ }
  await loadLocalConfigs()
}
async function loadLocalConfigs() {
  const data: any = await listLocalIpConfigs()
  localConfigs.value = data.items
}
function openAdd(iface: IfaceInfo) {
  targetIface.value = iface
  addForm.ip = ''
  addForm.prefix = iface.addresses.some((a) => a.includes(':')) ? 64 : 24
  addForm.remark = ''
  addVisible.value = true
}
async function saveAdd() {
  if (!targetIface.value) return
  // 前端校验（NM-10 双重校验的前端侧）
  const ip = addForm.ip.trim()
  const isV4 = /^\d{1,3}(\.\d{1,3}){3}$/.test(ip)
  const isV6 = ip.includes(':')
  if (!isV4 && !isV6) { ElMessage.error('IP 地址格式无效'); return }
  if (isV4 && (addForm.prefix < 0 || addForm.prefix > 32)) { ElMessage.error('IPv4 前缀需 0-32'); return }
  if (isV6 && (addForm.prefix < 0 || addForm.prefix > 128)) { ElMessage.error('IPv6 前缀需 0-128'); return }
  await addLocalIpConfig({ iface: targetIface.value.name, ip, prefix: addForm.prefix, remark: addForm.remark })
  ElMessage.success(local.supported
    ? '已保存（临时地址，需点击「即时下发」才会生效）'
    : '已保存（当前为非 Linux 平台，仅入库持久化，不下发）')
  addVisible.value = false
  await loadLocalConfigs()
}
async function applyLocal(row: any) {
  await applyLocalIpConfig(row.id)
  ElMessage.success('已在本机下发临时地址（如已存在则跳过，不重复添加）')
}
async function removeLocal(row: any) {
  const { value } = await ElMessageBox.confirm(
    '是否同时从本机移除该地址？取消 = 仅删除配置记录（默认）。非 Linux 平台下移除选项不可用。',
    '删除 IP 配置',
    { distinguishCancelAndClose: true, confirmButtonText: '同时移除', cancelButtonText: '仅删记录', type: 'warning' }
  ).catch((act) => ({ value: act === 'confirm' }))
  const alsoRemove = (value === true || value === 'confirm') && local.supported
  await deleteLocalIpConfig(row.id, alsoRemove)
  ElMessage.success(alsoRemove ? '已删除并从本机移除' : '已删除配置记录')
  await loadLocalConfigs()
}
async function reloadLocal() {
  const data: any = await reloadLocalIpConfigs()
  ElMessage.success(`收敛完成：补齐 ${data.applied.length} 条，已存在跳过 ${data.skipped.length} 条（只增不删）`)
}

// ---------- 设备网口信息（只读） ----------
const devices = ref<any[]>([])
const deviceId = ref<number | null>(null)
const deviceIfaces = ref<IfaceInfo[]>([])
const current = computed(() => devices.value.find((d) => d.id === deviceId.value))
const canView = computed(() => current.value?.os_type === 'linux')
const blockReason = computed(() => {
  if (!current.value) return ''
  if (current.value.os_type === 'unknown') {
    return '该设备操作系统类型未知：请先完成 SSH 连接（自动探测）或在设备管理中手动标注操作系统类型'
  }
  return '该功能仅支持 Linux 设备'
})
async function loadDeviceIfaces() {
  deviceIfaces.value = []
  if (!deviceId.value || !canView.value) return
  try {
    const data: any = await getInterfaces(deviceId.value)
    deviceIfaces.value = data.interfaces
  } catch { /* 错误由拦截器提示 */ }
}

onMounted(async () => {
  await loadLocal()
  const data: any = await listDevices()
  devices.value = data.items
})
</script>
