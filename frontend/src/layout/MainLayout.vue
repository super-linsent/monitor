<template>
  <el-container style="height: 100vh">
    <el-aside width="220px" class="aside">
      <div class="logo">澜森特监控系统</div>
      <el-menu :default-active="$route.path" router background-color="#1f2d3d"
               text-color="#bfcbd9" active-text-color="#409eff" style="border-right:none">
        <template v-for="item in menus" :key="item.code">
          <el-menu-item :index="item.path">
            <el-icon><component :is="iconOf(item.code)" /></el-icon>
            <span>{{ item.name }}</span>
          </el-menu-item>
          <el-menu-item v-if="item.code === 'system'" index="/system/roles">
            <el-icon><Setting /></el-icon><span>角色管理</span>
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
import { changeMyPassword } from '../api'

const router = useRouter()
const store = useAuthStore()

const menus = computed(() => {
  const items = store.menuItems.filter((m) => m.path !== '/monitor')
  return items
})
const username = computed(() => store.username)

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
.aside { background: #1f2d3d; }
.logo { color: #fff; font-size: 16px; font-weight: 600; text-align: center; padding: 20px 0; letter-spacing: 2px; }
.header { display: flex; justify-content: space-between; align-items: center; border-bottom: 1px solid #e6e6e6; background: #fff; }
.user-box { display: flex; align-items: center; }
.main { background: #f5f7fa; }
</style>
