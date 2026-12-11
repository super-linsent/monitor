<template>
  <div class="ai-panel">
    <div class="ai-header">
      <span>AI 运维助手</span>
      <el-button size="small" v-perm="'ai:config'" @click="cfgVisible = true">模型配置</el-button>
    </div>

    <!-- AI-02 配置引导 -->
    <el-alert v-if="ready && !llmConfigured" type="warning" :closable="false"
              title="尚未配置 AI 模型接入信息" description="请点击右上角「模型配置」填写 API 地址、Key 与模型名称"
              style="margin:8px" />

    <div class="ai-messages" ref="msgEl">
      <template v-for="(m, i) in messages" :key="i">
        <div v-if="m.type === 'plan'" class="msg msg-plan">
          <b>排查计划</b>: {{ m.summary }}
          <ol style="margin:6px 0 0 18px"><li v-for="(s, j) in m.steps" :key="j">{{ s }}</li></ol>
          <div v-if="i === planPendingIndex" style="margin-top:8px">
            <el-button size="small" type="primary" @click="confirmPlan">确认执行（AI 将在终端自动敲命令）</el-button>
          </div>
        </div>
        <div v-else-if="m.type === 'plan_confirmed'" class="msg msg-sys">计划已确认，开始执行…（命令将自动输入到左侧 SSH 终端）</div>
        <div v-else-if="m.type === 'command'" class="msg msg-cmd">
          <div><b>命令</b>: <code>{{ m.command }}</code></div>
          <div style="color:#909399;font-size:12px">{{ m.purpose }} ·
            <el-tag size="small" :type="verdictTag(m.verdict)">{{ verdictLabel(m.verdict) }}</el-tag>
          </div>
        </div>
        <div v-else-if="m.type === 'command_output'" class="msg msg-out">
          <pre>$ {{ m.command }} → exit {{ m.exit_code }}
{{ m.output }}</pre>
        </div>
        <div v-else-if="m.type === 'approval_request'" class="msg msg-approval">
          <el-alert type="warning" :closable="false">
            <template #title>待审批命令（AI-11 写操作）</template>
            <code style="word-break:break-all">{{ m.command }}</code>
            <div style="font-size:12px;color:#909399">风险: {{ m.risk }}</div>
          </el-alert>
          <div style="margin-top:8px;display:flex;gap:8px" v-if="canApprove">
            <el-button size="small" type="success" @click="decide(m.approval_id, 'approve')">批准执行</el-button>
            <el-button size="small" type="danger" @click="decide(m.approval_id, 'reject')">拒绝</el-button>
            <el-button size="small" @click="openModify(m)">修改后执行</el-button>
          </div>
        </div>
        <div v-else-if="m.type === 'command_denied'" class="msg msg-sys">
          ❌ 命令被禁止: {{ m.reason }}
        </div>
        <div v-else-if="m.type === 'approval_timeout'" class="msg msg-sys">⏰ 审批超时，视为拒绝</div>
        <div v-else-if="m.type === 'conclusion'" class="msg msg-conclusion">
          <b>排查结论</b>
          <div>现象: {{ m.content?.phenomenon }}</div>
          <div>关键发现:<ul style="margin:4px 0 0 16px"><li v-for="(f, j) in m.content?.findings || []" :key="j">{{ f }}</li></ul></div>
          <div>根因: {{ m.content?.root_cause }}</div>
          <div>建议:<ul style="margin:4px 0 0 16px"><li v-for="(f, j) in m.content?.recommendations || []" :key="j">{{ f }}</li></ul></div>
          <div style="margin-top:8px" v-if="canExport">
            <el-button size="small" type="primary" @click="exportReport">导出 Markdown 报告</el-button>
          </div>
        </div>
        <div v-else-if="m.type === 'error'" class="msg msg-sys">⚠️ {{ m.message }}</div>
        <div v-else-if="m.type === 'paused'" class="msg msg-sys">⏸ {{ m.message }}</div>
        <div v-else-if="m.type === 'user'" class="msg msg-user">{{ m.content }}</div>
      </template>
    </div>

    <div class="ai-input">
      <el-input v-model="input" type="textarea" :rows="2"
                placeholder="描述要排查的问题，如：nginx 502 了，帮我排查" @keydown.enter.exact.prevent="ask" />
      <div style="margin-top:6px;display:flex;gap:8px;justify-content:flex-end">
        <el-button size="small" @click="endSession">结束会话</el-button>
        <el-button type="primary" :disabled="!llmConfigured || ended" @click="ask">发送</el-button>
      </div>
    </div>

    <!-- 模型配置 -->
    <el-dialog v-model="cfgVisible" title="AI 模型配置" width="500px">
      <el-form :model="cfg" label-width="110px">
        <el-form-item label="API 地址" required>
          <el-input v-model="cfg.base_url" placeholder="https://api.example.com/v1" />
        </el-form-item>
        <el-form-item label="API Key" :required="!apiKeySet">
          <el-input v-model="cfg.api_key" type="password" show-password
                    :placeholder="apiKeySet ? `已保存（尾号 ${apiKeyTail}），留空不修改` : 'sk-...'" />
        </el-form-item>
        <el-form-item label="模型名称" required><el-input v-model="cfg.model" placeholder="gpt-4o / qwen-max ..." /></el-form-item>
        <el-form-item label="Temperature"><el-input-number v-model="cfg.temperature" :min="0" :max="2" :step="0.1" /></el-form-item>
        <el-form-item label="最大 Token"><el-input-number v-model="cfg.max_tokens" :min="256" :max="128000" :step="256" /></el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="cfgVisible = false">取消</el-button>
        <el-button type="primary" @click="saveCfg">保存并测试</el-button>
      </template>
    </el-dialog>

    <!-- 修改后执行 -->
    <el-dialog v-model="modifyVisible" title="修改命令后执行" width="520px">
      <el-input v-model="modifyCmd" type="textarea" :rows="3" />
      <el-alert type="info" :closable="false" title="修改后的命令将重新经过策略层校验" style="margin-top:8px" />
      <template #footer>
        <el-button @click="modifyVisible = false">取消</el-button>
        <el-button type="primary" @click="decide(modifyApprovalId, 'modify')">执行</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { wsUrl, getAiConfig, setAiConfig } from '../api'
import { useAuthStore } from '../stores/auth'

const props = defineProps<{ sessionId: number; deviceId: number }>()

const store = useAuthStore()
const canApprove = computed(() => store.perms.includes('ai:approve'))
const canExport = computed(() => store.perms.includes('report:export'))

const ready = ref(false)
const llmConfigured = ref(false)
const ended = ref(false)
const messages = ref<any[]>([])
const input = ref('')
const msgEl = ref<HTMLElement>()
// 待确认计划的索引（最近一条 plan；确认/超时/暂停后置为 -1）
const planPendingIndex = ref(-1)
let ws: WebSocket | null = null

const cfgVisible = ref(false)
const cfg = reactive<any>({ base_url: '', api_key: '', model: '', temperature: 0.3, max_tokens: 4096 })
const apiKeySet = ref(false)
const apiKeyTail = ref('')

const modifyVisible = ref(false)
const modifyCmd = ref('')
const modifyApprovalId = ref('')

const verdictLabel = (v: string) => ({ forbidden: '禁止', requires_approval: '需审批', read_only: '只读/自主执行' }[v] || v)
const verdictTag = (v: string) => ({ forbidden: 'danger', requires_approval: 'warning', read_only: 'success' }[v] || 'info')

function connect() {
  ws = new WebSocket(wsUrl(`/ws/ai/${props.sessionId}`))
  ws.onopen = () => { /* ready 由服务端推送 */ }
  ws.onmessage = (ev) => {
    try {
      const m = JSON.parse(ev.data)
      if (m.type === 'ready') {
        ready.value = true
        llmConfigured.value = m.llm_configured
        return
      }
      messages.value.push(m)
      if (m.type === 'plan') planPendingIndex.value = messages.value.length - 1
      if (m.type === 'plan_confirmed' || m.type === 'paused' || m.type === 'error') planPendingIndex.value = -1
      nextTick(() => msgEl.value?.scrollTo({ top: 999999 }))
    } catch { /* ignore */ }
  }
}

function confirmPlan() {
  ws?.send(JSON.stringify({ type: 'confirm_plan' }))
  planPendingIndex.value = -1
}

function ask() {
  const content = input.value.trim()
  if (!content) return
  messages.value.push({ type: 'user', content })
  ws?.send(JSON.stringify({ type: 'chat', content }))
  input.value = ''
  nextTick(() => msgEl.value?.scrollTo({ top: 999999 }))
}

function decide(approvalId: string, decision: string) {
  ws?.send(JSON.stringify({
    type: 'approval', approval_id: approvalId, decision,
    command: decision === 'modify' ? modifyCmd.value : undefined
  }))
  modifyVisible.value = false
}

function openModify(m: any) {
  modifyApprovalId.value = m.approval_id
  modifyCmd.value = m.command
  modifyVisible.value = true
}

async function loadCfg() {
  try {
    const c: any = await getAiConfig()
    cfg.base_url = c.base_url
    cfg.model = c.model
    cfg.temperature = c.temperature
    cfg.max_tokens = c.max_tokens
    apiKeySet.value = !!c.api_key_tail
    apiKeyTail.value = c.api_key_tail || ''
    if (c.base_url && c.model) llmConfigured.value = true
  } catch { /* 未配置 */ }
}

async function saveCfg() {
  if (!cfg.base_url || !cfg.model) { ElMessage.warning('请填写 API 地址与模型名称'); return }
  await setAiConfig(cfg)
  ElMessage.success('配置已保存并测试通过')
  llmConfigured.value = true
  cfgVisible.value = false
}

function endSession() {
  ended.value = true
  ws?.close()
  ElMessage.info('会话已结束，可在「AI 运维」页导出报告')
}

function exportReport() {
  const a = document.createElement('a')
  a.href = `/api/ai/sessions/${props.sessionId}/report?include_full_output=true&token=${localStorage.getItem('token')}`
  a.download = `report-session-${props.sessionId}.md`
  a.click()
}

onMounted(() => { connect(); loadCfg() })
onBeforeUnmount(() => ws?.close())
</script>

<style scoped>
.ai-panel { display: flex; flex-direction: column; height: 520px; border: 1px solid #dcdfe6; border-radius: 6px; background: #fff; }
.ai-header { display: flex; justify-content: space-between; align-items: center; padding: 8px 12px; border-bottom: 1px solid #eee; font-weight: 600; }
.ai-messages { flex: 1; overflow-y: auto; padding: 10px; background: #fafafa; }
.msg { margin-bottom: 10px; padding: 8px 10px; border-radius: 6px; font-size: 13px; }
.msg-user { background: #ecf5ff; border-left: 3px solid #409eff; }
.msg-plan { background: #f0f9eb; border-left: 3px solid #67c23a; }
.msg-cmd { background: #fdf6ec; border-left: 3px solid #e6a23c; }
.msg-out pre { margin: 4px 0 0; white-space: pre-wrap; word-break: break-all; background: #1e1e1e; color: #d4d4d4; padding: 8px; border-radius: 4px; max-height: 200px; overflow: auto; }
.msg-approval { background: #fef0f0; border-left: 3px solid #f56c6c; }
.msg-conclusion { background: #f0f9eb; border-left: 3px solid #67c23a; }
.msg-sys { color: #909399; background: #f4f4f5; }
.ai-input { padding: 10px; border-top: 1px solid #eee; }
</style>
