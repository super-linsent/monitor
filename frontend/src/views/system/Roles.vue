<template>
  <el-card>
    <div style="display:flex;justify-content:space-between;margin-bottom:12px">
      <h3 style="margin:0">角色管理（按钮级权限分配）</h3>
      <el-button type="primary" @click="openCreate">新增角色</el-button>
    </div>
    <el-table :data="roles">
      <el-table-column prop="id" label="ID" width="60" />
      <el-table-column prop="name" label="角色名称" width="140" />
      <el-table-column prop="code" label="编码" width="140">
        <template #default="{ row }">
          <span>{{ row.code }}</span>
          <el-tag v-if="row.code === 'admin'" size="small" type="success" style="margin-left:6px">内置</el-tag>
        </template>
      </el-table-column>
      <el-table-column prop="remark" label="说明" min-width="160" />
      <el-table-column label="操作" width="260">
        <template #default="{ row }">
          <!-- admin 角色只提供只读的「查看权限」，权限由菜单管理统一维护 -->
          <el-button v-if="row.code === 'admin'" size="small" type="info" plain @click="openViewPerms(row)">查看权限</el-button>
          <el-button v-else size="small" type="primary" @click="openPerms(row)">分配权限</el-button>
          <el-button size="small" @click="openEdit(row)">编辑</el-button>
          <el-button size="small" type="danger" :disabled="row.code === 'admin'" @click="removeRole(row)">删除</el-button>
        </template>
      </el-table-column>
    </el-table>
  </el-card>

  <!-- 新增/编辑角色 -->
  <el-dialog v-model="formVisible" :title="editingId ? '编辑角色' : '新增角色'" width="480px">
    <el-form :model="form" label-width="90px">
      <el-form-item label="角色名称" required>
        <el-input v-model="form.name" maxlength="50" placeholder="如：审计员" />
      </el-form-item>
      <el-form-item label="角色编码" required>
        <el-input v-model="form.code" maxlength="50" placeholder="仅字母、数字、_ 和 -，如 auditor"
                  :disabled="isAdminEditing" />
        <div v-if="isAdminEditing" style="color:#909399;font-size:12px;line-height:1.6">
          内置管理员角色编码不可修改
        </div>
        <div v-else style="color:#909399;font-size:12px;line-height:1.6">
          编码用于权限判定与接口调用，建议使用小写英文；创建后不建议改动
        </div>
      </el-form-item>
      <el-form-item label="说明">
        <el-input v-model="form.remark" type="textarea" :rows="3" maxlength="200" placeholder="角色用途说明" />
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="formVisible = false">取消</el-button>
      <el-button type="primary" :loading="saving" @click="saveRole">保存</el-button>
    </template>
  </el-dialog>

  <!-- 权限分配 / 查看（admin 只读：与分配同款显示，仅禁用勾选框） -->
  <el-dialog v-model="permVisible" :title="`${permViewOnly ? '查看权限' : '权限分配'} - ${current?.name || ''}`" width="620px">
    <div v-if="permViewOnly" class="perm-view-tip">
      <el-icon color="#909399"><Lock /></el-icon>
      <span>内置管理员角色拥有当前全部生效权限，此处仅可查看不可修改。</span>
    </div>
    <div class="perm-tree-wrap" :class="{ 'is-readonly': permViewOnly }">
      <el-tree ref="treeRef" :data="tree" :show-checkbox="true" node-key="id"
               :props="treeProps" default-expand-all />
    </div>
    <template #footer>
      <el-button @click="permVisible = false">{{ permViewOnly ? '关闭' : '取消' }}</el-button>
      <el-button v-if="!permViewOnly" type="primary" @click="savePerms">保存</el-button>
    </template>
  </el-dialog>
</template>

<script setup lang="ts">
import { computed, nextTick, onMounted, reactive, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { listRoles, createRole, updateRole, deleteRole, permissionTree, assignRolePerms } from '../../api'
import type { ElTree } from 'element-plus'

interface PermNode { id: number; parentId: number; name: string; code: string; type: string; children: PermNode[] }

const roles = ref<any[]>([])
const tree = ref<PermNode[]>([])
const permVisible = ref(false)
const permViewOnly = ref(false)
const current = ref<any>(null)
const treeRef = ref<InstanceType<typeof ElTree>>()
// 查看模式下用图标区分菜单/按钮，更直观
const treeProps = computed(() => ({
  label: (data: PermNode) => data.name,
  children: 'children',
  // 查看权限模式下整棵树节点禁用（复选框置灰、不可勾选）
  disabled: () => permViewOnly.value,
}))

const formVisible = ref(false)
const saving = ref(false)
const editingId = ref<number | null>(null)
const form = reactive({ name: '', code: '', remark: '' })
const isAdminEditing = computed(() => editingId.value !== null && form.code === 'admin')

async function load() {
  const r: any = await listRoles()
  roles.value = r.items
}
async function buildTree() {
  const data: any = await permissionTree()
  const flat: any[] = data.items
  const map = new Map<number, PermNode>()
  flat.forEach((p) => map.set(p.id, { ...p, children: [] }))
  const roots: PermNode[] = []
  flat.forEach((p) => {
    const node = map.get(p.id)!
    if (p.parentId === 0) roots.push(node)
    else map.get(p.parentId)?.children.push(node)
  })
  tree.value = roots
}
async function openPerms(row: any) {
  current.value = row
  permViewOnly.value = false
  await buildTree()
  permVisible.value = true
  await nextTick()
  // 勾选已有权限
  const ids: number[] = row.perm_ids || []
  ids.forEach((id) => treeRef.value?.setChecked(id, true, false))
}
// admin 角色只读查看当前拥有的权限（不可勾选/保存）
async function openViewPerms(row: any) {
  current.value = row
  permViewOnly.value = true
  await buildTree()
  permVisible.value = true
  await nextTick()
  const ids: number[] = row.perm_ids || []
  ids.forEach((id) => treeRef.value?.setChecked(id, true, false))
}
async function savePerms() {
  // 仅提交叶子（button）+ 勾选的菜单，避免父节点自动半选导致误报
  const checked = treeRef.value?.getCheckedKeys(false) as number[]
  await assignRolePerms(current.value.id, checked)
  ElMessage.success('权限已更新，重新登录后生效')
  permVisible.value = false
  await load()
}

function openCreate() {
  editingId.value = null
  form.name = ''
  form.code = ''
  form.remark = ''
  formVisible.value = true
}
function openEdit(row: any) {
  editingId.value = row.id
  form.name = row.name || ''
  form.code = row.code || ''
  form.remark = row.remark || ''
  formVisible.value = true
}
function validateForm(): boolean {
  if (!form.name.trim()) {
    ElMessage.warning('请填写角色名称')
    return false
  }
  if (!form.code.trim()) {
    ElMessage.warning('请填写角色编码')
    return false
  }
  if (!/^[A-Za-z0-9_-]+$/.test(form.code.trim())) {
    ElMessage.warning('角色编码只能包含字母、数字、_ 和 -')
    return false
  }
  return true
}
async function saveRole() {
  if (!validateForm()) return
  saving.value = true
  try {
    const payload = { name: form.name.trim(), code: form.code.trim(), remark: form.remark.trim() }
    if (editingId.value !== null) {
      await updateRole(editingId.value, payload)
      ElMessage.success('角色已更新')
    } else {
      await createRole(payload)
      ElMessage.success('角色已创建，可继续为其分配权限')
    }
    formVisible.value = false
    await load()
  } finally {
    saving.value = false
  }
}
async function removeRole(row: any) {
  try {
    await ElMessageBox.confirm(
      `确定删除角色「${row.name}」（编码 ${row.code}）吗？删除后该角色已分配的权限将一并移除。`,
      '删除角色',
      { type: 'warning', confirmButtonText: '删除', cancelButtonText: '取消' },
    )
  } catch {
    return
  }
  await deleteRole(row.id)
  ElMessage.success('角色已删除')
  await load()
}

onMounted(load)
</script>

<style scoped>
.perm-view-tip {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 12px;
  margin-bottom: 12px;
  font-size: 12px;
  line-height: 1.6;
  color: #606266;
  background: #f5f7fa;
  border: 1px solid #e4e7ed;
  border-radius: 6px;
}
.perm-tree-wrap {
  max-height: 460px;
  overflow-y: auto;
  padding: 12px 10px;
  background: #fff;
  border: 1px solid #ebeef5;
  border-radius: 8px;
}
.perm-tree-wrap :deep(.el-tree-node__content) {
  height: 32px;
  border-radius: 6px;
}
.perm-tree-wrap :deep(.el-tree-node__content:hover) {
  background: #f5f7fa;
}
/* 查看权限（只读）：复选框禁用置灰但保留选中样式，整行不可点击 */
.perm-tree-wrap.is-readonly :deep(.el-checkbox) {
  pointer-events: none;
}
.perm-tree-wrap.is-readonly :deep(.el-checkbox__inner) {
  cursor: not-allowed;
}
.perm-tree-wrap.is-readonly :deep(.el-checkbox.is-disabled.is-checked .el-checkbox__inner) {
  background-color: #a0cfff;
  border-color: #a0cfff;
}
.perm-tree-wrap.is-readonly :deep(.el-checkbox.is-disabled.is-checked .el-checkbox__inner::after) {
  border-color: #fff;
}
.perm-tree-wrap.is-readonly :deep(.el-checkbox.is-disabled .el-checkbox__inner) {
  background-color: #f2f6fc;
  border-color: #e4e7ed;
}
.perm-tree-wrap.is-readonly :deep(.el-tree-node__content) {
  cursor: default;
}
</style>
