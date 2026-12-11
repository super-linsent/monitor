<template>
  <el-card>
    <div style="display:flex;justify-content:space-between;margin-bottom:12px">
      <h3 style="margin:0">用户管理</h3>
      <el-button type="primary" @click="openForm()">新增用户</el-button>
    </div>
    <el-table :data="users">
      <el-table-column prop="id" label="ID" width="60" />
      <el-table-column prop="username" label="用户名" width="140" />
      <el-table-column prop="real_name" label="姓名" width="140" />
      <el-table-column prop="role_names" label="角色" min-width="160" />
      <el-table-column label="状态" width="90">
        <template #default="{ row }">
          <el-tag :type="row.status === 1 ? 'success' : 'danger'">{{ row.status === 1 ? '启用' : '禁用' }}</el-tag>
        </template>
      </el-table-column>
      <el-table-column prop="created_at" label="创建时间" width="170" />
      <el-table-column label="操作" width="260">
        <template #default="{ row }">
          <el-button size="small" @click="openForm(row)">编辑</el-button>
          <el-button size="small" @click="resetPwd(row)">重置密码</el-button>
          <el-button size="small" type="danger" @click="del(row)">删除</el-button>
        </template>
      </el-table-column>
    </el-table>
  </el-card>

  <el-dialog v-model="formVisible" :title="form.id ? '编辑用户' : '新增用户'" width="440px">
    <el-form :model="form" label-width="90px">
      <el-form-item label="用户名" required><el-input v-model="form.username" :disabled="!!form.id" /></el-form-item>
      <el-form-item v-if="!form.id" label="密码" required>
        <el-input v-model="form.password" type="password" show-password placeholder="至少 6 位" />
      </el-form-item>
      <el-form-item label="姓名"><el-input v-model="form.real_name" /></el-form-item>
      <el-form-item label="角色">
        <el-select v-model="form.role_ids" multiple style="width:100%">
          <el-option v-for="r in roles" :key="r.id" :value="r.id" :label="r.name" />
        </el-select>
      </el-form-item>
      <el-form-item label="状态">
        <el-switch v-model="form.status" :active-value="1" :inactive-value="0" />
      </el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="formVisible = false">取消</el-button>
      <el-button type="primary" @click="save">保存</el-button>
    </template>
  </el-dialog>
</template>

<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { listUsers, createUser, updateUser, deleteUser, resetPassword, listRoles } from '../../api'

const users = ref<any[]>([])
const roles = ref<any[]>([])
const formVisible = ref(false)
const form = reactive<any>({ id: 0, username: '', password: '', real_name: '', role_ids: [], status: 1 })

async function load() {
  const u: any = await listUsers()
  users.value = u.items
  const r: any = await listRoles()
  roles.value = r.items
}
function openForm(row?: any) {
  Object.assign(form, row
    ? { id: row.id, username: row.username, password: '', real_name: row.real_name, role_ids: row.role_ids || [], status: row.status }
    : { id: 0, username: '', password: '', real_name: '', role_ids: [], status: 1 })
  formVisible.value = true
}
async function save() {
  if (form.id) {
    await updateUser(form.id, { real_name: form.real_name, role_ids: form.role_ids, status: form.status })
  } else {
    await createUser(form)
  }
  ElMessage.success('保存成功')
  formVisible.value = false
  await load()
}
async function resetPwd(row: any) {
  const { value } = await ElMessageBox.prompt(`为用户 ${row.username} 设置新密码（至少 6 位）`, '重置密码', { inputType: 'password' })
  if (!value || value.length < 6) { ElMessage.error('密码至少 6 位'); return }
  await resetPassword(row.id, value)
  ElMessage.success('已重置')
}
async function del(row: any) {
  await ElMessageBox.confirm(`确定删除用户 ${row.username}？`, '删除确认', { type: 'warning' })
  await deleteUser(row.id)
  await load()
}

onMounted(load)
</script>
