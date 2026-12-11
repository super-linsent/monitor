import { createRouter, createWebHistory } from 'vue-router'
import { useAuthStore } from '../stores/auth'

const routes = [
  { path: '/login', component: () => import('../views/Login.vue') },
  {
    path: '/',
    component: () => import('../layout/MainLayout.vue'),
    redirect: '/dashboard',
    children: [
      { path: 'dashboard', component: () => import('../views/Dashboard.vue'), meta: { perm: 'dashboard', title: '设备概览' } },
      { path: 'devices', component: () => import('../views/DeviceList.vue'), meta: { perm: 'device', title: '设备管理' } },
      { path: 'monitor/:id', component: () => import('../views/DeviceMonitor.vue'), meta: { perm: 'monitor', title: '设备监控' } },
      { path: 'network', component: () => import('../views/NetworkView.vue'), meta: { perm: 'network', title: '网络管理' } },
      { path: 'ai', component: () => import('../views/AiSessions.vue'), meta: { perm: 'ai', title: 'AI 运维' } },
      { path: 'audit', component: () => import('../views/AuditLog.vue'), meta: { perm: 'audit', title: '审计日志' } },
      { path: 'system/users', component: () => import('../views/system/Users.vue'), meta: { perm: 'system', title: '用户管理' } },
      { path: 'system/roles', component: () => import('../views/system/Roles.vue'), meta: { perm: 'system', title: '角色管理' } }
    ]
  },
  { path: '/:pathMatch(.*)*', redirect: '/dashboard' }
]

const router = createRouter({ history: createWebHistory(), routes })

router.beforeEach(async (to) => {
  const store = useAuthStore()
  if (to.path === '/login') return true
  if (!store.token) return '/login'
  if (!store.perms.length) {
    try {
      await store.loadProfile()
    } catch {
      return '/login'
    }
  }
  if (to.meta.perm && !store.perms.includes(to.meta.perm as string)) {
    return '/dashboard'
  }
  return true
})

export default router
