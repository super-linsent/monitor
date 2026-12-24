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
      <el-button v-perm="'device:edit'" @click="openTemplates">SNMP 模板管理</el-button>
      <el-button v-perm="'device:create'" type="primary" @click="openForm()">新增设备</el-button>
    </div>

    <el-table :data="devices" style="width:100%">
      <el-table-column prop="name" label="名称" min-width="140" />
      <el-table-column prop="host" label="主机地址" min-width="140" />
      <el-table-column label="SSH 端口" width="85">
        <template #default="{ row }">{{ row.ssh_port }}</template>
      </el-table-column>
      <el-table-column label="SNMP 端口" width="90">
        <template #default="{ row }">
          <span v-if="row.collect_mode === 'snmp'">{{ row.snmp_port }}</span>
          <span v-else style="color:#c0c4cc">-</span>
        </template>
      </el-table-column>
      <el-table-column label="采集方式" width="110">
        <template #default="{ row }">
          <el-tag :type="row.collect_mode === 'snmp' ? 'warning' : 'success'" size="small">
            {{ row.collect_mode === 'snmp' ? 'SNMP' : 'SSH' }}
          </el-tag>
          <el-tag v-if="row.collect_mode === 'snmp'" size="small" type="info" style="margin-left:4px">
            {{ row.snmp_version === 'v3' ? 'v3' : 'v2c' }}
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
      <el-table-column label="SNMP 模板" width="130">
        <template #default="{ row }">
          <template v-if="row.collect_mode === 'snmp'">
            <el-tag v-if="row.snmp_template_key" size="small" type="warning">{{ row.snmp_template_key }}</el-tag>
            <span v-else style="color:#909399;font-size:12px">自动匹配</span>
          </template>
          <span v-else style="color:#c0c4cc">-</span>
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
          <el-radio value="snmp">SNMP 轮询</el-radio>
        </el-radio-group>
      </el-form-item>
      <el-form-item label="SSH 端口">
        <el-input-number v-model="form.ssh_port" :min="1" :max="65535" />
        <span v-if="form.collect_mode === 'snmp'" style="font-size:12px;color:#909399;margin-left:8px">
          用于 SSH 终端 / AI 排查，与 SNMP 采集互不影响
        </span>
      </el-form-item>
      <template v-if="form.collect_mode === 'snmp'">
        <el-form-item label="SNMP 端口">
          <el-input-number v-model="form.snmp_port" :min="1" :max="65535" />
        </el-form-item>
        <el-form-item label="SNMP 版本">
          <el-radio-group v-model="form.snmp_version">
            <el-radio value="v2c">v2c</el-radio>
            <el-radio value="v3">v3（USM）</el-radio>
          </el-radio-group>
        </el-form-item>
        <template v-if="form.snmp_version === 'v3'">
          <el-form-item label="v3 用户名" required>
            <el-input v-model="form.snmp_v3_username" placeholder="USM 用户名" />
          </el-form-item>
          <el-form-item label="安全级别">
            <el-select v-model="form.snmp_v3_level" style="width:100%">
              <el-option label="noAuthNoPriv（仅用户名，不认证不加密）" value="noAuthNoPriv" />
              <el-option label="authNoPriv（认证不加密）" value="authNoPriv" />
              <el-option label="authPriv（认证且加密）" value="authPriv" />
            </el-select>
          </el-form-item>
          <template v-if="form.snmp_v3_level !== 'noAuthNoPriv'">
            <el-form-item label="认证协议">
              <el-select v-model="form.snmp_v3_auth_protocol" style="width:100%">
                <el-option label="MD5" value="MD5" />
                <el-option label="SHA1" value="SHA1" />
                <el-option label="SHA224" value="SHA224" />
                <el-option label="SHA256（推荐）" value="SHA256" />
                <el-option label="SHA384" value="SHA384" />
                <el-option label="SHA512" value="SHA512" />
              </el-select>
            </el-form-item>
            <el-form-item label="认证密码" :required="!form.has_snmp_v3_auth_password">
              <el-input v-model="form.snmp_v3_auth_password" type="password" show-password
                        :placeholder="form.has_snmp_v3_auth_password ? '已配置（留空保持不变）' : '认证密码（至少 8 位）'" />
            </el-form-item>
          </template>
          <template v-if="form.snmp_v3_level === 'authPriv'">
            <el-form-item label="加密协议">
              <el-select v-model="form.snmp_v3_priv_protocol" style="width:100%">
                <el-option label="DES" value="DES" />
                <el-option label="AES128（推荐）" value="AES128" />
                <el-option label="AES192" value="AES192" />
                <el-option label="AES256" value="AES256" />
              </el-select>
            </el-form-item>
            <el-form-item label="加密密码" :required="!form.has_snmp_v3_priv_password">
              <el-input v-model="form.snmp_v3_priv_password" type="password" show-password
                        :placeholder="form.has_snmp_v3_priv_password ? '已配置（留空保持不变）' : '加密密码（至少 8 位）'" />
            </el-form-item>
          </template>
          <div style="font-size:12px;color:#909399;margin:-4px 0 8px 90px">
            密码按只写不读加密存储；修改留空表示保持原值。MD5/SHA1 配 AES192/AES256 时自动启用 Blumenthal 密钥扩展
          </div>
        </template>
        <el-form-item v-else label="Community">
          <el-input v-model="form.snmp_community" type="password" show-password
                    :placeholder="form.has_snmp ? '已配置（留空保持不变）' : '如 public'" />
        </el-form-item>
        <el-form-item label="OID 模板">
          <el-select v-model="form.snmp_template_id" placeholder="自动匹配（按 sysObjectID）" clearable style="width:100%">
            <el-option v-for="t in templates" :key="t.id" :label="`${t.name} (${t.template_key})`" :value="t.id" />
          </el-select>
          <div style="font-size:12px;color:#909399;margin-top:4px">
            留空则按设备 sysObjectID / sysDescr 自动匹配内置模板；特殊机型可指定模板或新建自定义模板
          </div>
        </el-form-item>
        <el-alert type="info" :closable="false"
                  title="SNMP 采集只依赖 SNMP 端口（默认 161）；SSH 端口用于终端/AI 排查，两者可同时配置、互不影响"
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

  <!-- SNMP OID 模板管理 -->
  <el-dialog v-model="tplVisible" title="SNMP OID 模板" width="900px">
    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:10px">
      <span style="font-size:12px;color:#909399">模板 = 逻辑指标 → 候选 OID 映射；设备未指定模板时按 sysObjectID / sysDescr 自动匹配</span>
      <el-button v-perm="'device:edit'" size="small" type="primary" @click="openTplForm()">新建模板</el-button>
    </div>
    <el-table :data="templates" size="small" max-height="420">
      <el-table-column prop="template_key" label="标识" width="140" />
      <el-table-column prop="name" label="名称" min-width="200" />
      <el-table-column label="匹配规则" min-width="180">
        <template #default="{ row }">
          <span style="font-size:12px">{{ (row.match_prefixes || []).join(', ') || '—' }}</span>
          <div v-if="(row.sys_descr_keywords || []).length" style="font-size:12px;color:#909399">
            关键字: {{ row.sys_descr_keywords.join(', ') }}
          </div>
        </template>
      </el-table-column>
      <el-table-column label="指标数" width="70">
        <template #default="{ row }">{{ Object.keys(row.metrics || {}).length }}</template>
      </el-table-column>
      <el-table-column label="类型" width="70">
        <template #default="{ row }">
          <el-tag size="small" :type="row.is_builtin ? 'info' : 'success'">{{ row.is_builtin ? '内置' : '自定义' }}</el-tag>
        </template>
      </el-table-column>
      <el-table-column label="操作" width="140">
        <template #default="{ row }">
          <el-button v-perm="'device:edit'" size="small" link type="primary" @click="openTplForm(row)">编辑</el-button>
          <el-button v-perm="'device:edit'" size="small" link type="danger" :disabled="!!row.is_builtin" @click="removeTemplate(row)">删除</el-button>
        </template>
      </el-table-column>
    </el-table>
    <el-alert type="info" :closable="false" style="margin-top:10px"
              title="支持 collector：scalar（单值 GET）、walk（列遍历，agg=avg/sum/first）、mem_pair（total-avail）、disk（hrStorageTable）" />
  </el-dialog>

  <!-- 模板编辑 -->
  <el-dialog v-model="tplFormVisible" :title="tplForm.id ? '编辑 SNMP 模板' : '新建 SNMP 模板'" width="780px">
    <el-form :model="tplForm" label-width="110px">
      <el-form-item label="模板标识" required>
        <el-input v-model="tplForm.template_key" :disabled="!!tplForm.id" placeholder="如 my-switch（字母数字-_，创建后不可改）" />
      </el-form-item>
      <el-form-item label="名称" required><el-input v-model="tplForm.name" /></el-form-item>
      <el-form-item label="sysObjectID 前缀">
        <el-input v-model="tplForm.match_prefixes_text" placeholder="逗号分隔，如 1.3.6.1.4.1.2011,1.3.6.1.4.1.9" />
      </el-form-item>
      <el-form-item label="sysDescr 关键字">
        <el-input v-model="tplForm.sys_descr_keywords_text" placeholder="逗号分隔小写关键字，如 huawei,vrp" />
      </el-form-item>
      <el-form-item label="指标定义（JSON）" required>
        <el-input v-model="tplForm.metrics_text" type="textarea" :rows="14" style="font-family:monospace"
                  placeholder='{"cpu":{"collector":"walk","agg":"avg","scale":"none","candidates":[{"oid":"1.3.6.1.2.1.25.3.3.1.2"}]}}' />
        <div style="font-size:12px;color:#909399;margin-top:4px">
          指标名：cpu / memory / memory_total / swap / swap_total / load1 / load5 / load15 / net_in / net_out / uptime / sys_descr / disk；
          scale 可选 none / kb2mb / bytes2mb / hundredths；disk 的 storage_types 填 hrStorageType 的磁盘类 OID
        </div>
      </el-form-item>
      <el-form-item label="备注"><el-input v-model="tplForm.remark" /></el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="tplFormVisible = false">取消</el-button>
      <el-button type="primary" @click="saveTemplate">保存</el-button>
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
import { listDevices, createDevice, updateDevice, deleteDevice, saveCredential, getCredential, setOsType,
  listSnmpTemplates, createSnmpTemplate, updateSnmpTemplate, deleteSnmpTemplate } from '../api'

const devices = ref<any[]>([])
const templates = ref<any[]>([])
const query = reactive({ keyword: '', status: '', group: '' })

const groupOptions = computed(() => [...new Set(devices.value.map((d) => d.group_name))])

async function loadTemplates() {
  const data: any = await listSnmpTemplates()
  templates.value = data.items || []
}
async function load() {
  const data: any = await listDevices({ keyword: query.keyword, status: query.status, group: query.group })
  devices.value = data.items
}

// ---- SNMP 模板管理 ----
const tplVisible = ref(false)
async function openTemplates() {
  await loadTemplates()
  tplVisible.value = true
}
const tplFormVisible = ref(false)
const tplForm = reactive<any>({ id: 0, template_key: '', name: '', match_prefixes_text: '', sys_descr_keywords_text: '', metrics_text: '{}', remark: '' })
function openTplForm(row?: any) {
  if (row) {
    Object.assign(tplForm, {
      id: row.id, template_key: row.template_key, name: row.name,
      match_prefixes_text: (row.match_prefixes || []).join(','),
      sys_descr_keywords_text: (row.sys_descr_keywords || []).join(','),
      metrics_text: JSON.stringify(row.metrics || {}, null, 2),
      remark: row.remark || '',
    })
  } else {
    Object.assign(tplForm, { id: 0, template_key: '', name: '', match_prefixes_text: '', sys_descr_keywords_text: '', metrics_text: '{\n  "cpu": {\n    "collector": "walk",\n    "agg": "avg",\n    "scale": "none",\n    "candidates": [{"oid": "1.3.6.1.2.1.25.3.3.1.2"}]\n  }\n}', remark: '' })
  }
  tplFormVisible.value = true
}
async function saveTemplate() {
  let metrics: any
  try { metrics = JSON.parse(tplForm.metrics_text) } catch { ElMessage.error('指标定义不是合法 JSON'); return }
  const payload = {
    template_key: tplForm.template_key.trim(),
    name: tplForm.name.trim(),
    match_prefixes: tplForm.match_prefixes_text.split(',').map((s: string) => s.trim()).filter(Boolean),
    sys_descr_keywords: tplForm.sys_descr_keywords_text.split(',').map((s: string) => s.trim()).filter(Boolean),
    metrics,
    remark: tplForm.remark,
  }
  if (tplForm.id) await updateSnmpTemplate(tplForm.id, payload)
  else await createSnmpTemplate(payload)
  ElMessage.success('模板已保存')
  tplFormVisible.value = false
  await loadTemplates()
}
async function removeTemplate(row: any) {
  await ElMessageBox.confirm(`确定删除模板「${row.name}」吗？`, '删除确认', { type: 'warning' })
  await deleteSnmpTemplate(row.id)
  ElMessage.success('已删除')
  await loadTemplates()
}

// ---- 设备表单 ----
const formVisible = ref(false)
const blankForm = () => ({
  id: 0, name: '', host: '', ssh_port: 22, group_name: '默认分组', tags: '', remark: '', collect_mode: 'ssh',
  snmp_port: 161, snmp_community: '', has_snmp: false, snmp_template_id: null as number | null,
  snmp_version: 'v2c', snmp_v3_username: '', snmp_v3_level: 'authNoPriv',
  snmp_v3_auth_protocol: 'SHA256', snmp_v3_auth_password: '',
  snmp_v3_priv_protocol: 'AES128', snmp_v3_priv_password: '',
  has_snmp_v3_auth_password: false, has_snmp_v3_priv_password: false,
})
const form = reactive<any>(blankForm())
function openForm(row?: any) {
  Object.assign(form, blankForm())
  if (row) {
    const { snmp_community, snmp_v3_auth_password, snmp_v3_priv_password, ...rest } = row
    Object.assign(form, rest)
    form.snmp_community = ''
    form.snmp_v3_auth_password = ''
    form.snmp_v3_priv_password = ''
    form.has_snmp = !!row.has_snmp
    form.has_snmp_v3_auth_password = !!row.has_snmp_v3_auth_password
    form.has_snmp_v3_priv_password = !!row.has_snmp_v3_priv_password
  }
  formVisible.value = true
}
async function saveForm() {
  if (form.collect_mode === 'snmp' && form.snmp_version === 'v3') {
    if (!form.snmp_v3_username || !form.snmp_v3_username.trim()) {
      ElMessage.error('请填写 SNMP v3 用户名'); return
    }
    if (form.snmp_v3_level !== 'noAuthNoPriv' && !form.has_snmp_v3_auth_password && !form.snmp_v3_auth_password) {
      ElMessage.error('请填写 SNMP v3 认证密码'); return
    }
    if (form.snmp_v3_level === 'authPriv' && !form.has_snmp_v3_priv_password && !form.snmp_v3_priv_password) {
      ElMessage.error('请填写 SNMP v3 加密密码'); return
    }
  }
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

onMounted(async () => { await loadTemplates(); await load() })
</script>
