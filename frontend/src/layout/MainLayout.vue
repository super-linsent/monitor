<template>
  <el-container style="height: 100vh">
    <el-aside width="220px" class="aside">
      <div class="logo">{{ settings.site_name }}</div>
      <el-menu :default-active="$route.path" router :background-color="settings.aside_bg"
               :text-color="settings.aside_text" :active-text-color="settings.theme_primary" style="border-right:none">
        <template v-for="item in menus" :key="item.code">
          <!-- 有子菜单时渲染为可展开分组；分组自身 path 作为首个子菜单（如「系统管理」点进去是用户管理） -->
          <el-sub-menu v-if="item.children && item.children.length" :index="item.code">
            <template #title>
              <el-icon><component :is="iconOf(item.code)" /></el-icon>
              <span>{{ item.name }}</span>
            </template>
            <el-menu-item v-if="item.path && canShowSelf(item)" :index="item.path">
              <el-icon><component :is="iconOf(item.code === 'system' ? 'system:user' : item.code)" /></el-icon>
              <span>{{ item.code === 'system' ? '用户管理' : item.name }}</span>
            </el-menu-item>
            <el-menu-item v-for="c in item.children" :key="c.code" :index="c.path">
              <el-icon><component :is="iconOf(c.code)" /></el-icon>
              <span>{{ c.name }}</span>
            </el-menu-item>
          </el-sub-menu>
          <el-menu-item v-else :index="item.path">
            <el-icon><component :is="iconOf(item.code)" /></el-icon>
            <span>{{ item.name }}</span>
          </el-menu-item>
        </template>
      </el-menu>
    </el-aside>
    <el-container>
      <el-header class="header">
        <div class="crumb">{{ $route.meta.title || '' }}</div>
        <div class="user-box">
          <span style="margin-right: 12px">{{ username }}</span>
          <el-dropdown @command="onCommand">
            <el-avatar size="32">{{ username.slice(0, 1).toUpperCase() }}</el-avatar>
            <template #dropdown>
              <el-dropdown-menu>
                <el-dropdown-item command="password">修改密码</el-dropdown-item>
                <el-dropdown-item command="logout" divided>退出登录</el-dropdown-item>
              </el-dropdown-menu>
            </template>
          </el-dropdown>
        </div>
      </el-header>
      <el-main class="main"><router-view /></el-main>
    </el-container>
  </el-container>

  <el-dialog v-model="pwdVisible" title="修改密码" width="420px">
    <el-form label-width="90px">
      <el-form-item label="原密码"><el-input v-model="pwdForm.old_password" type="password" show-password /></el-form-item>
      <el-form-item label="新密码"><el-input v-model="pwdForm.new_password" type="password" show-password /></el-form-item>
    </el-form>
    <template #footer>
      <el-button @click="pwdVisible = false">取消</el-button>
      <el-button type="primary" @click="doChangePwd">确定</el-button>
    </template>
  </el-dialog>
</template>

<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { useAuthStore } from '../stores/auth'
import { useSettingsStore } from '../stores/settings'
import { changeMyPassword } from '../api'

const router = useRouter()
const store = useAuthStore()
const settings = useSettingsStore()

// 菜单树：父菜单在前、子菜单挂到 children（按 sort 排序）
const menus = computed(() => {
  const items = store.menuItems.filter((m) => m.path !== '/monitor')
  const sorted = [...items].sort((a, b) => (a.sort ?? 0) - (b.sort ?? 0) || a.id - b.id)
  const map = new Map<number, any>()
  sorted.forEach((m) => map.set(m.id, { ...m, children: [] as any[] }))
  const roots: any[] = []
  sorted.forEach((m) => {
    const node = map.get(m.id)!
    const parent = m.parentId && map.get(m.parentId)
    if (parent) parent.children.push(node)
    else roots.push(node)
  })
  // 系统管理分组下固定挂「角色管理」（不在权限菜单表中，避免被误删；按 system:role 权限显隐）
  const system = roots.find((r) => r.code === 'system')
  if (system && store.perms.includes('system:role')) {
    system.children.push({ id: -1, name: '角色管理', code: 'system:role', path: '/system/roles', children: [] })
  }
  // 清理无任何可见子项的分组（例如系统管理被隐藏或未授权时）
  return roots.filter((r) => {
    const hasOwnPath = r.path && (r.code !== 'system' || store.perms.includes('system:user'))
    return (r.children && r.children.length > 0) || hasOwnPath || !r.children
  })
})
const username = computed(() => store.username)

// 分组自身作为首个子菜单时的显示条件（「系统管理」分组下的「用户管理」需要 system:user 权限）
function canShowSelf(item: any) {
  if (item.code !== 'system') return true
  return store.perms.includes('system:user')
}

const iconOf = (code: string) => ({
  dashboard: 'Monitor', device: 'Cpu', network: 'Connection', ai: 'ChatDotRound',
  audit: 'Document', system: 'Setting'
}[code] || 'Menu')

const pwdVisible = ref(false)
const pwdForm = reactive({ old_password: '', new_password: '' })

function onCommand(cmd: string) {
  if (cmd === 'logout') {
    store.logout()
    router.push('/login')
  } else if (cmd === 'password') {
    pwdForm.old_password = ''
    pwdForm.new_password = ''
    pwdVisible.value = true
  }
}

async function doChangePwd() {
  await changeMyPassword(pwdForm)
  ElMessage.success('密码修改成功')
  pwdVisible.value = false
}
</script>

<style scoped>
.aside { background: var(--app-aside-bg, #1f2d3d); }
.logo { color: #fff; font-size: 16px; font-weight: 600; text-align: center; padding: 20px 0; letter-spacing: 2px;
        white-space: nowrap; overflow: hidden; text-overflow: ellipsis; padding-left: 8px; padding-right: 8px; }
.header { display: flex; justify-content: space-between; align-items: center; border-bottom: 1px solid #e6e6e6; background: #fff; }
.user-box { display: flex; align-items: center; }
.main { background: #f5f7fa; }
</style>
