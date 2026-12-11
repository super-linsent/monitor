<template>
  <el-card>
    <div style="display:flex;justify-content:space-between;margin-bottom:12px">
      <h3 style="margin:0">角色管理（按钮级权限分配）</h3>
    </div>
    <el-table :data="roles">
      <el-table-column prop="id" label="ID" width="60" />
      <el-table-column prop="name" label="角色名称" width="140" />
      <el-table-column prop="code" label="编码" width="120" />
      <el-table-column prop="remark" label="说明" min-width="160" />
      <el-table-column label="操作" width="160">
        <template #default="{ row }">
          <el-button size="small" type="primary" @click="openPerms(row)">分配权限</el-button>
        </template>
      </el-table-column>
    </el-table>
  </el-card>

  <el-dialog v-model="permVisible" :title="`权限分配 - ${current?.name || ''}`" width="560px">
    <el-tree ref="treeRef" :data="tree" show-checkbox node-key="id"
             :props="{ label: 'name', children: 'children' }" default-expand-all />
    <template #footer>
      <el-button @click="permVisible = false">取消</el-button>
      <el-button type="primary" @click="savePerms">保存</el-button>
    </template>
  </el-dialog>
</template>

<script setup lang="ts">
import { nextTick, onMounted, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { listRoles, permissionTree, assignRolePerms } from '../../api'
import type { ElTree } from 'element-plus'

interface PermNode { id: number; parentId: number; name: string; code: string; type: string; children: PermNode[] }

const roles = ref<any[]>([])
const tree = ref<PermNode[]>([])
const permVisible = ref(false)
const current = ref<any>(null)
const treeRef = ref<InstanceType<typeof ElTree>>()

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
  await buildTree()
  permVisible.value = true
  await nextTick()
  // 勾选已有权限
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

onMounted(load)
</script>
