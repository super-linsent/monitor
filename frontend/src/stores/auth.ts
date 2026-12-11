import { defineStore } from 'pinia'
import { profile } from '../api'

export const useAuthStore = defineStore('auth', {
  state: () => ({
    token: localStorage.getItem('token') || '',
    userId: 0,
    username: '',
    roles: [] as string[],
    perms: [] as string[],  // 权限码全集（按钮级）
    menus: [] as any[]
  }),
  getters: {
    hasPerm: (state) => (code: string) =>
      state.perms.includes(code),
    menuItems: (state) => state.menus
  },
  actions: {
    async loadProfile() {
      const data: any = await profile()
      this.userId = data.id
      this.username = data.username
      this.roles = data.roles || []
      this.perms = data.perms || []
      this.menus = data.menus || []
    },
    setToken(t: string) {
      this.token = t
      localStorage.setItem('token', t)
    },
    logout() {
      this.token = ''
      localStorage.removeItem('token')
    }
  }
})
