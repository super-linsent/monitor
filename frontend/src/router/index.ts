import { createRouter, createWebHistory } from 'vue-router'
import { useAuthStore } from '../stores/auth'

/**
 * 当前用户首个可访问菜单路径（菜单被隐藏/未授权时用于回落，避免重定向到已被隐藏的 dashboard）
 * 仅取能被路由 meta.perm 放行的菜单（system 分组自身 path 为 /system/users，同样按 system 判断）
 * 若没有任何可用菜单返回 fallback；路由守卫里再兜底避免死循环。
 */
export function firstMenuPath(fallback = '/dashboard'): string {
  const store = useAuthStore()
  const hit = store.menus.find(
    (m: any) => m.path && m.path !== '/monitor' && store.perms.includes(m.code),
  )
  return hit?.path || fallback
}

const routes = [
  { path: '/login', component: () => import('../views/Login.vue') },
  {
    path: '/',
    component: () => import('../layout/MainLayout.vue'),
    redirect: () => firstMenuPath('/dashboard'),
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
  {
    // 后门：菜单管理（仅 admin 角色可进入，不在侧边栏显示）
    path: '/back/menuManage',
    component: () => import('../layout/MainLayout.vue'),
    meta: { adminOnly: true, title: '菜单管理' },
    children: [
      { path: '', component: () => import('../views/back/MenuManage.vue'), meta: { adminOnly: true, title: '菜单管理' } }
    ]
  },
  { path: '/:pathMatch(.*)*', redirect: () => firstMenuPath('/dashboard') }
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
    // 目标页无权限时回落到当前第一个可用菜单，避免 dashboard 被隐藏后死循环
    const fallback = firstMenuPath()
    if (fallback === to.path) return true
    return fallback
  }
  // 后门：菜单管理仅 admin 角色可进入
  if (to.matched.some((r) => r.meta.adminOnly) && !store.roles.includes('admin')) {
    return firstMenuPath()
  }
  return true
})

export default router
