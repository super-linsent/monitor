<template>
  <el-card>
    <div style="display:flex;gap:12px;align-items:center;margin-bottom:12px;flex-wrap:wrap">
      <el-input v-model="query.keyword" placeholder="按名称/IP 搜索" style="width:220px" clearable @change="load" />
      <el-select v-model="query.status" placeholder="状态" style="width:130px" clearable @change="load">
        <el-option label="在线" value="online" /><el-option label="离线" value="offline" />
        <el-option label="认证失败" value="auth_failed" /><el-option label="未知" value="unknown" />
      </el-select>
      <el-select v-model="query.group" placeholder="分组" style="width:150px" clearable @change="load">
        <el-option v-for="g in groupOptions" :key="g" :label="g" :value="g" />
      </el-select>
      <div style="flex:1" />
      <el-button v-perm="'device:create'" type="primary" @click="openForm()">新增设备</el-button>
    </div>

    <el-table :data="devices" style="width:100%">
      <el-table-column prop="name" label="名称" min-width="140" />
      <el-table-column prop="host" label="主机地址" min-width="140" />
      <el-table-column prop="ssh_port" label="端口" width="70">
        <template #default="{ row }">{{ row.collect_mode === 'snmp' ? row.snmp_port : row.ssh_port }}</template>
      </el-table-column>
      <el-table-column label="采集方式" width="90">
        <template #default="{ row }">
          <el-tag :type="row.collect_mode === 'snmp' ? 'warning' : 'success'" size="small">
            {{ row.collect_mode === 'snmp' ? 'SNMP' : 'SSH' }}
          </el-tag>
        </template>
      </el-table-column>
      <el-table-column prop="group_name" label="分组" width="100" />
      <el-table-column prop="tags" label="标签" width="120" />
      <el-table-column label="操作系统" width="110">
        <template #default="{ row }">
          <el-tag :type="{ linux: 'success', other: 'warning', unknown: 'info' }[row.os_type] || 'info'">
            {{ { linux: 'Linux', other: '非 Linux', unknown: '未识别' }[row.os_type] || '未识别' }}
          </el-tag>
        </template>
      </el-table-column>
      <el-table-column label="SSH 凭据" width="90">
        <template #default="{ row }">
          <el-tag :type="row.has_credential ? 'success' : 'info'">{{ row.has_credential ? '已保存' : '未配置' }}</el-tag>
        </template>
      </el-table-column>
      <el-table-column label="操作" width="330">
        <template #default="{ row }">
          <el-button v-perm="'device:credential'" size="small" @click="openCredential(row)">SSH 凭据</el-button>
          <el-button v-perm="'device:edit'" size="small" @click="openForm(row)">编辑</el-button>
          <el-button v-perm.disable="'device:edit'" size="small" @click="openOsType(row)">标注系统</el-button>
          <el-button v-perm="'device:delete'" size="small" type="danger" @click="onDelete(row)">删除</el-button>
          <el-button size="small" type="primary" link @click="$router.push(`/monitor/${row.id}`)">监控</el-button>
        </template>
      </el-table-column>
    </el-table>
  </el-card>

  <!-- 设备表单 -->
  <el-dialog v-model="formVisible" :title="form.id ? '编辑设备' : '新增设备'" width="480px">
    <el-form :model="form" label-width="90px">
      <el-form-item label="设备名称" required><el-input v-model="form.name" /></el-form-item>
      <el-form-item label="主机地址" required><el-input v-model="form.host" placeholder="IP 或域名" /></el-form-item>
      <el-form-item label="采集方式">
        <el-radio-group v-model="form.collect_mode">
          <el-radio value="ssh">SSH（Linux /proc）</el-radio>
          <el-radio value="snmp">SNMP 轮询（v2c）</el-radio>
        </el-radio-group>
      </el-form-item>
      <el-form-item v-if="form.collect_mode === 'ssh'" label="SSH 端口">
        <el-input-number v-model="form.ssh_port" :min="1" :max="65535" />
      </el-form-item>
      <template v-else>
        <el-form-item label="SNMP 端口">
          <el-input-number v-model="form.snmp_port" :min="1" :max="65535" />
        </el-form-item>
        <el-form-item label="Community">
          <el-input v-model="form.snmp_community" type="password" show-password
                    :placeholder="form.has_snmp ? '已配置（留空保持不变）' : '如 public，仅支持 v2c'" />
        </el-form-item>
        <el-alert type="info" :closable="false"
                  title="SNMP 采集无需 SSH：设备需启用 snmpd 且允许本系统 IP 访问；终端/AI 排查仍需 SSH 凭据"
                  style="margin-bottom:8px" />
      </template>
      <el-form-item label="分组"><el-input v-model="form.group_name" /></el-form-item>
      <el-form-item label="标签"><el-input v-model="form.tags" placeholder="逗号分隔" /></el-form-item>
      <el-form-item label="备注"><el-input v-model="form.remark" type="textarea" /></el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="formVisible = false">取消</el-button>
      <el-button type="primary" @click="saveForm">保存</el-button>
    </template>
  </el-dialog>

  <!-- SSH 凭据（DM-05/06/08） -->
  <el-dialog v-model="credVisible" :title="`SSH 登录信息 - ${credDevice?.name || ''}`" width="520px">
    <el-alert v-if="credExists" type="warning" :closable="false"
              title="已保存凭据（出于安全不可读回）。留空字段表示保持不变。" style="margin-bottom:12px" />
    <el-form :model="credForm" label-width="110px">
      <el-form-item label="认证方式">
        <el-radio-group v-model="credForm.auth_type">
          <el-radio value="password">密码</el-radio>
          <el-radio value="key">私钥</el-radio>
        </el-radio-group>
      </el-form-item>
      <el-form-item label="用户名" required><el-input v-model="credForm.username" /></el-form-item>
      <el-form-item v-if="credForm.auth_type === 'password'" label="密码" :required="!credExists">
        <el-input v-model="credForm.password" type="password" show-password placeholder="••••••••" />
      </el-form-item>
      <el-form-item v-if="credForm.auth_type === 'key'" label="私钥内容" :required="!credExists">
        <el-input v-model="credForm.private_key" type="textarea" :rows="6"
                  placeholder="-----BEGIN OPENSSH PRIVATE KEY-----" />
      </el-form-item>
      <el-form-item v-if="credForm.auth_type === 'key'" label="私钥口令">
        <el-input v-model="credForm.passphrase" type="password" show-password placeholder="无则留空" />
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="credVisible = false">取消</el-button>
      <el-button type="primary" @click="saveCred">保存并生效</el-button>
    </template>
  </el-dialog>

  <!-- OS 标注（DM-10） -->
  <el-dialog v-model="osVisible" title="标注操作系统类型" width="400px">
    <el-alert type="info" :closable="false" title="手动标注优先于自动探测结果；IP 管理功能仅 Linux 设备可用" style="margin-bottom:12px" />
    <el-radio-group v-model="osValue">
      <el-radio value="linux">Linux</el-radio>
      <el-radio value="other">非 Linux</el-radio>
      <el-radio value="unknown">未知</el-radio>
    </el-radio-group>
    <template #footer>
      <el-button @click="osVisible = false">取消</el-button>
      <el-button type="primary" @click="saveOsType">确定</el-button>
    </template>
  </el-dialog>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { listDevices, createDevice, updateDevice, deleteDevice, saveCredential, getCredential, setOsType } from '../api'

const devices = ref<any[]>([])
const query = reactive({ keyword: '', status: '', group: '' })

const groupOptions = computed(() => [...new Set(devices.value.map((d) => d.group_name))])

async function load() {
  const data: any = await listDevices({ keyword: query.keyword, status: query.status, group: query.group })
  devices.value = data.items
}

// ---- 设备表单 ----
const formVisible = ref(false)
const blankForm = () => ({ id: 0, name: '', host: '', ssh_port: 22, group_name: '默认分组', tags: '', remark: '', collect_mode: 'ssh', snmp_port: 161, snmp_community: '', has_snmp: false })
const form = reactive<any>(blankForm())
function openForm(row?: any) {
  Object.assign(form, blankForm())
  if (row) {
    const { snmp_community, ...rest } = row
    Object.assign(form, rest)
    form.snmp_community = ''
    form.has_snmp = !!row.has_snmp
  }
  formVisible.value = true
}
async function saveForm() {
  if (form.id) await updateDevice(form.id, form)
  else await createDevice(form)
  ElMessage.success('保存成功')
  formVisible.value = false
  await load()
}

// ---- 删除（DM-04 级联提示） ----
async function onDelete(row: any) {
  await ElMessageBox.confirm(
    `确定删除设备「${row.name}」吗？将级联删除其 SSH 凭据、探测端口与 IP 配置记录，不可恢复。`,
    '删除确认', { type: 'warning', confirmButtonText: '删除', cancelButtonText: '取消' }
  )
  await deleteDevice(row.id)
  ElMessage.success('已删除')
  await load()
}

// ---- 凭据 ----
const credVisible = ref(false)
const credDevice = ref<any>(null)
const credExists = ref(false)
const credForm = reactive<any>({ auth_type: 'password', username: '', password: '', private_key: '', passphrase: '' })
async function openCredential(row: any) {
  credDevice.value = row
  const c: any = await getCredential(row.id)
  credExists.value = !!c.has_credential
  credForm.username = c.username || ''
  credForm.auth_type = c.auth_type || 'password'
  credForm.password = ''
  credForm.private_key = ''
  credForm.passphrase = ''
  credVisible.value = true
}
async function saveCred() {
  await saveCredential(credDevice.value.id, credForm)
  ElMessage.success('凭据已加密保存，下次连接即时生效')
  credVisible.value = false
  await load()
}

// ---- OS 标注 ----
const osVisible = ref(false)
const osDevice = ref<any>(null)
const osValue = ref('unknown')
function openOsType(row: any) {
  osDevice.value = row
  osValue.value = row.os_type
  osVisible.value = true
}
async function saveOsType() {
  await setOsType(osDevice.value.id, osValue.value)
  ElMessage.success('已更新，相关功能可用性即时生效')
  osVisible.value = false
  await load()
}

onMounted(load)
</script>
