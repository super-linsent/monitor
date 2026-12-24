<template>
  <el-card style="margin-bottom:16px">
    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:12px">
      <div>
        <h3 style="margin:0;display:inline-block">外观设置</h3>
        <el-tag size="small" type="warning" style="margin-left:8px">站点名称 / 主题配色</el-tag>
      </div>
    </div>
    <el-form :model="appearance" label-width="100px" style="max-width:720px" @submit.prevent>
      <el-row :gutter="16">
        <el-col :span="12">
          <el-form-item label="站点名称">
            <el-input v-model="appearance.site_name" maxlength="64" show-word-limit
                      placeholder="菜单顶部 logo 显示的文字" />
          </el-form-item>
        </el-col>
        <el-col :span="12">
          <el-form-item label="登录页标题">
            <el-input v-model="appearance.login_title" maxlength="64" show-word-limit
                      placeholder="登录页与浏览器标签标题" />
          </el-form-item>
        </el-col>
        <el-col :span="12">
          <el-form-item label="主题色">
            <div class="color-line">
              <el-color-picker v-model="appearance.theme_primary" />
              <el-input v-model="appearance.theme_primary" maxlength="7" style="width:110px" placeholder="#409eff" />
              <span class="color-hint">按钮、链接、选中态</span>
            </div>
          </el-form-item>
        </el-col>
        <el-col :span="12">
          <el-form-item label="侧栏背景色">
            <div class="color-line">
              <el-color-picker v-model="appearance.aside_bg" />
              <el-input v-model="appearance.aside_bg" maxlength="7" style="width:110px" placeholder="#1f2d3d" />
            </div>
          </el-form-item>
        </el-col>
        <el-col :span="12">
          <el-form-item label="侧栏文字色">
            <div class="color-line">
              <el-color-picker v-model="appearance.aside_text" />
              <el-input v-model="appearance.aside_text" maxlength="7" style="width:110px" placeholder="#bfcbd9" />
            </div>
          </el-form-item>
        </el-col>
      </el-row>
      <el-form-item>
        <el-button type="primary" :loading="savingAppearance" @click="saveAppearance">保存外观</el-button>
        <el-button @click="resetAppearance">恢复默认</el-button>
        <span class="color-hint" style="margin-left:10px">保存后立即生效（公开只读接口，登录页也同步）</span>
      </el-form-item>
    </el-form>
  </el-card>

  <el-card>
    <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:12px">
      <div>
        <h3 style="margin:0;display:inline-block">菜单管理</h3>
        <el-tag size="small" type="warning" style="margin-left:8px">后门页面 · 仅管理员可见</el-tag>
      </div>
      <div>
        <el-switch v-model="showHidden" active-text="显示已隐藏项" style="margin-right:12px" />
        <el-button @click="load">刷新</el-button>
        <el-button type="primary" @click="openCreate('menu')">新增菜单</el-button>
        <el-button type="primary" plain @click="openCreate('button')">新增按钮</el-button>
      </div>
    </div>

    <el-alert type="info" :closable="false" show-icon style="margin-bottom:12px">
      <template #title>
        修改实时生效：隐藏的菜单/按钮对管理员及所有角色不再显示、不可分配（已授权限保留，重新显示后恢复）；
        删除会同时清理各角色对它的授权；管理员角色的权限集合始终等于当前生效的权限。
      </template>
    </el-alert>

    <el-table :data="treeData" row-key="id" default-expand-all :tree-props="{ children: 'children' }" border>
      <el-table-column label="名称" min-width="200">
        <template #default="{ row }">
          <span :style="{ color: row.status === 0 ? '#c0c4cc' : 'inherit' }">
            {{ row.name }}
          </span>
          <el-tag v-if="row.status === 0" size="small" type="info" style="margin-left:6px">已隐藏</el-tag>
        </template>
      </el-table-column>
      <el-table-column prop="code" label="权限编码" min-width="150" />
      <el-table-column label="类型" width="80" align="center">
        <template #default="{ row }">
          <el-tag size="small" :type="row.type === 'menu' ? 'success' : 'info'">
            {{ row.type === 'menu' ? '菜单' : '按钮' }}
          </el-tag>
        </template>
      </el-table-column>
      <el-table-column prop="path" label="路由路径" min-width="150" />
      <el-table-column prop="sort" label="排序" width="70" align="center" />
      <el-table-column label="状态" width="80" align="center">
        <template #default="{ row }">
          <el-tag size="small" :type="row.status === 1 ? 'success' : 'danger'">
            {{ row.status === 1 ? '显示' : '隐藏' }}
          </el-tag>
        </template>
      </el-table-column>
      <el-table-column label="操作" width="330" fixed="right">
        <template #default="{ row }">
          <el-button size="small" link type="primary" @click="openCreateChild(row)">新增子项</el-button>
          <el-button size="small" link type="primary" @click="openEdit(row)">编辑</el-button>
          <el-button size="small" link :disabled="isFirst(row)" @click="move(row, 'up')">上移</el-button>
          <el-button size="small" link :disabled="isLast(row)" @click="move(row, 'down')">下移</el-button>
          <el-button size="small" link :type="row.status === 1 ? 'warning' : 'success'" @click="toggleStatus(row)">
            {{ row.status === 1 ? '隐藏' : '显示' }}
          </el-button>
          <el-button size="small" link type="danger" @click="remove(row)">删除</el-button>
        </template>
      </el-table-column>
    </el-table>
  </el-card>

  <!-- 新增/编辑菜单或按钮 -->
  <el-dialog v-model="formVisible" :title="editingId ? '编辑' + typeLabel(form.type) : '新增' + typeLabel(form.type)" width="520px">
    <el-form :model="form" label-width="90px">
      <el-form-item label="类型" required>
        <el-radio-group v-model="form.type">
          <el-radio label="menu">菜单</el-radio>
          <el-radio label="button">按钮</el-radio>
        </el-radio-group>
      </el-form-item>
      <el-form-item label="父级">
        <el-select v-model="form.parentId" style="width:100%">
          <el-option :value="0" label="无（顶级菜单）" />
          <el-option v-for="p in parentOptions" :key="p.id" :value="p.id" :label="parentLabel(p)" />
        </el-select>
      </el-form-item>
      <el-form-item label="名称" required>
        <el-input v-model="form.name" maxlength="50" placeholder="如：设备管理 / 导出报告" />
      </el-form-item>
      <el-form-item label="权限编码" required>
        <el-input v-model="form.code" maxlength="60" placeholder="如：device / device:create" />
        <div style="color:#909399;font-size:12px;line-height:1.6">仅字母、数字、_ - : .；前端按钮通过该编码控制显隐</div>
      </el-form-item>
      <el-form-item v-if="form.type === 'menu'" label="路由路径">
        <el-input v-model="form.path" maxlength="120" placeholder="如：/devices" />
        <div style="color:#909399;font-size:12px;line-height:1.6">
          必须与前端路由一致（/dashboard、/devices、/network、/ai、/audit、/system/users 等）
        </div>
      </el-form-item>
      <el-form-item label="排序">
        <el-input-number v-model="form.sort" :min="0" :max="9999" />
        <span style="color:#909399;font-size:12px;margin-left:8px">同级内按此排序</span>
      </el-form-item>
      <el-form-item label="状态">
        <el-switch v-model="form.status" :active-value="1" :inactive-value="0" active-text="显示" inactive-text="隐藏" />
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="formVisible = false">取消</el-button>
      <el-button type="primary" :loading="saving" @click="save">保存</el-button>
    </template>
  </el-dialog>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import {
  listBackMenus, listBackMenuParents, createBackMenu, updateBackMenu,
  deleteBackMenu, setBackMenuStatus, moveBackMenu,
  getSettings, saveSettings,
} from '../../api'
import { useSettingsStore, DEFAULT_SETTINGS } from '../../stores/settings'

interface MenuNode {
  id: number; parentId: number; name: string; code: string; type: string
  path: string; sort: number; status: number; children: MenuNode[]
}

const raw = ref<MenuNode[]>([])
const parents = ref<any[]>([])
const showHidden = ref(true)

const formVisible = ref(false)
const saving = ref(false)
const editingId = ref<number | null>(null)
const form = reactive({
  parentId: 0, name: '', code: '', type: 'menu', path: '', sort: 0, status: 1,
})

function typeLabel(t: string) { return t === 'menu' ? '菜单' : '按钮' }

/** 构建完整树（含已隐藏），用于编辑时的父级选择与排序判断 */
const fullTree = computed<MenuNode[]>(() => {
  const map = new Map<number, MenuNode>()
  raw.value.forEach((m) => map.set(m.id, { ...m, children: [] }))
  const roots: MenuNode[] = []
  raw.value.forEach((m) => {
    const node = map.get(m.id)!
    const parent = m.parentId && map.get(m.parentId)
    if (parent) parent.children.push(node)
    else roots.push(node)
  })
  const sortRec = (list: MenuNode[]) => {
    list.sort((a, b) => a.sort - b.sort || a.id - b.id)
    list.forEach((n) => sortRec(n.children))
  }
  sortRec(roots)
  return roots
})

// 展示用树：如关闭「显示已隐藏项」，把 status=0 的节点整棵裁剪掉
function pruneHidden(list: MenuNode[]): MenuNode[] {
  return list
    .filter((n) => n.status === 1)
    .map((n) => ({ ...n, children: pruneHidden(n.children) }))
}
const treeData = computed<MenuNode[]>(() => {
  const t = fullTree.value
  return showHidden.value ? t : pruneHidden(t)
})

// 父级候选：菜单节点，按层级加缩进；编辑时排除自身及其后代
function collectSubtreeIds(node: MenuNode, set: Set<number>) {
  set.add(node.id)
  node.children.forEach((c) => collectSubtreeIds(c, set))
}
function findNode(list: MenuNode[], id: number): MenuNode | null {
  for (const n of list) {
    if (n.id === id) return n
    const f = findNode(n.children, id)
    if (f) return f
  }
  return null
}
const parentOptions = computed(() => {
  const excluded = new Set<number>()
  if (editingId.value !== null) {
    const node = findNode(fullTree.value, editingId.value)
    if (node) collectSubtreeIds(node, excluded)
  }
  const list: { id: number; depth: number; item: any }[] = []
  const walk = (nodes: MenuNode[], depth: number) => {
    nodes.forEach((n) => {
      if (n.type !== 'menu' || excluded.has(n.id)) return
      list.push({ id: n.id, depth, item: n })
      walk(n.children, depth + 1)
    })
  }
  walk(fullTree.value, 0)
  return list.map((x) => ({ ...x.item, _depth: x.depth }))
})
function parentLabel(p: any) {
  return `${'　'.repeat(p._depth)}${p.name}（${p.code}）${p.status === 0 ? ' [已隐藏]' : ''}`
}

// 上移/下移可用判断（取完整树中的同级节点）
function siblingsOf(node: MenuNode): MenuNode[] {
  const findList = (list: MenuNode[], parentId: number): MenuNode[] => {
    const holder = list.find((n) => n.id === parentId)
    if (holder) return holder.children
    for (const n of list) {
      const r = findList(n.children, parentId)
      if (r.length) return r
    }
    return []
  }
  return node.parentId === 0 ? fullTree.value : findList(fullTree.value, node.parentId)
}
function siblingPos(node: MenuNode) {
  const sibs = siblingsOf(node)
  return sibs.findIndex((s) => s.id === node.id)
}
function isFirst(node: MenuNode) { return siblingPos(node) <= 0 }
function isLast(node: MenuNode) {
  const sibs = siblingsOf(node)
  return siblingPos(node) >= sibs.length - 1
}

async function load() {
  const r: any = await listBackMenus()
  raw.value = r.items || []
}
async function loadParents() {
  const r: any = await listBackMenuParents()
  parents.value = r.items || []
  return parents.value
}

function resetForm() {
  form.parentId = 0
  form.name = ''
  form.code = ''
  form.type = 'menu'
  form.path = ''
  form.sort = 0
  form.status = 1
}

async function openCreate(type: 'menu' | 'button') {
  editingId.value = null
  resetForm()
  form.type = type
  await loadParents()
  formVisible.value = true
}
async function openCreateChild(row: any) {
  editingId.value = null
  resetForm()
  form.type = row.type === 'menu' ? 'menu' : 'button'
  await loadParents()
  form.parentId = row.id
  formVisible.value = true
}
async function openEdit(row: any) {
  editingId.value = row.id
  resetForm()
  form.parentId = row.parentId || 0
  form.name = row.name
  form.code = row.code
  form.type = row.type
  form.path = row.path || ''
  form.sort = row.sort ?? 0
  form.status = row.status ?? 1
  await loadParents()
  formVisible.value = true
}

function validate(): boolean {
  if (!form.name.trim()) { ElMessage.warning('请填写名称'); return false }
  if (!form.code.trim()) { ElMessage.warning('请填写权限编码'); return false }
  if (!/^[A-Za-z0-9_:.-]+$/.test(form.code.trim())) {
    ElMessage.warning('权限编码只能包含字母、数字、_ - : .')
    return false
  }
  if (form.type === 'menu' && !form.path.trim()) {
    ElMessage.warning('菜单需要填写路由路径')
    return false
  }
  if (form.type === 'menu' && form.parentId !== 0) {
    const parent = raw.value.find((m) => m.id === form.parentId)
    if (parent && parent.type !== 'menu') {
      ElMessage.warning('父级必须是菜单，不能是按钮')
      return false
    }
  }
  return true
}

async function save() {
  if (!validate()) return
  saving.value = true
  try {
    const payload = {
      parentId: form.parentId || 0,
      name: form.name.trim(),
      code: form.code.trim(),
      type: form.type,
      path: form.type === 'menu' ? form.path.trim() : '',
      sort: form.sort,
      status: form.status,
    }
    if (editingId.value !== null) {
      await updateBackMenu(editingId.value, payload)
      ElMessage.success('已保存')
    } else {
      await createBackMenu(payload)
      ElMessage.success('已创建')
    }
    formVisible.value = false
    await load()
  } finally {
    saving.value = false
  }
}

async function toggleStatus(row: any) {
  const next = row.status === 1 ? 0 : 1
  await setBackMenuStatus(row.id, next)
  ElMessage.success(next === 1 ? `已显示「${row.name}」` : `已隐藏「${row.name}」`)
  await load()
}

async function move(row: any, direction: 'up' | 'down') {
  const r: any = await moveBackMenu(row.id, direction)
  if (r && r.moved === false) {
    ElMessage.info('已在边界，无法继续移动')
  }
  await load()
}

async function remove(row: any) {
  const subCount = countSubtree(row)
  const tip = subCount > 1
    ? `确定删除「${row.name}」及其下 ${subCount - 1} 个子项吗？删除后各角色对它们的授权将一并移除，且不可恢复。`
    : `确定删除「${row.name}」（编码 ${row.code}）吗？删除后各角色对它的授权将一并移除，且不可恢复。`
  try {
    await ElMessageBox.confirm(tip, '删除确认', {
      type: 'warning', confirmButtonText: '删除', cancelButtonText: '取消',
    })
  } catch {
    return
  }
  await deleteBackMenu(row.id)
  ElMessage.success('已删除')
  await load()
}
function countSubtree(node: MenuNode): number {
  return 1 + node.children.reduce((acc, c) => acc + countSubtree(c), 0)
}

// ---------- 外观设置 ----------
const settingsStore = useSettingsStore()
const savingAppearance = ref(false)
const appearance = reactive({
  site_name: DEFAULT_SETTINGS.site_name,
  login_title: DEFAULT_SETTINGS.login_title,
  theme_primary: DEFAULT_SETTINGS.theme_primary,
  aside_bg: DEFAULT_SETTINGS.aside_bg,
  aside_text: DEFAULT_SETTINGS.aside_text,
})

async function loadAppearance() {
  const data: any = await getSettings()
  appearance.site_name = data.site_name || DEFAULT_SETTINGS.site_name
  appearance.login_title = data.login_title || DEFAULT_SETTINGS.login_title
  appearance.theme_primary = data.theme_primary || DEFAULT_SETTINGS.theme_primary
  appearance.aside_bg = data.aside_bg || DEFAULT_SETTINGS.aside_bg
  appearance.aside_text = data.aside_text || DEFAULT_SETTINGS.aside_text
}
function validColor(v: string) {
  return /^#[0-9a-fA-F]{6}$/.test(v)
}
async function saveAppearance() {
  if (!appearance.site_name.trim() || !appearance.login_title.trim()) {
    ElMessage.warning('站点名称与登录页标题不能为空')
    return
  }
  for (const [k, label] of [['theme_primary', '主题色'], ['aside_bg', '侧栏背景色'], ['aside_text', '侧栏文字色']]) {
    if (!validColor((appearance as any)[k])) {
      ElMessage.warning(`${label}格式应为 #RRGGBB`)
      return
    }
  }
  savingAppearance.value = true
  try {
    const data: any = await saveSettings({
      site_name: appearance.site_name.trim(),
      login_title: appearance.login_title.trim(),
      theme_primary: appearance.theme_primary.trim(),
      aside_bg: appearance.aside_bg.trim(),
      aside_text: appearance.aside_text.trim(),
    })
    settingsStore.setAll(data)
    ElMessage.success('外观已保存并生效')
  } finally {
    savingAppearance.value = false
  }
}
function resetAppearance() {
  appearance.site_name = DEFAULT_SETTINGS.site_name
  appearance.login_title = DEFAULT_SETTINGS.login_title
  appearance.theme_primary = DEFAULT_SETTINGS.theme_primary
  appearance.aside_bg = DEFAULT_SETTINGS.aside_bg
  appearance.aside_text = DEFAULT_SETTINGS.aside_text
}

onMounted(async () => {
  await Promise.all([load(), loadAppearance()])
})
</script>

<style scoped>
.color-line { display: flex; align-items: center; gap: 8px; width: 100%; }
.color-hint { color: #909399; font-size: 12px; }
</style>
