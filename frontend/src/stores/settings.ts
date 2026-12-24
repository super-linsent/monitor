import { defineStore } from 'pinia'
import { getPublicSettings } from '../api'

export interface AppSettings {
  site_name: string
  login_title: string
  theme_primary: string
  aside_bg: string
  aside_text: string
}

export const DEFAULT_SETTINGS: AppSettings = {
  site_name: '澜森特监控系统',
  login_title: '澜森特设备监控系统',
  theme_primary: '#409eff',
  aside_bg: '#1f2d3d',
  aside_text: '#bfcbd9',
}

/** 把 #rrggbb 与另一颜色按比例混合（t=0 为原色，t=1 为混合色） */
function mix(hex: string, target: [number, number, number], t: number): string {
  const h = hex.replace('#', '')
  const r = parseInt(h.slice(0, 2), 16)
  const g = parseInt(h.slice(2, 4), 16)
  const b = parseInt(h.slice(4, 6), 16)
  const to = (c: number, tc: number) => Math.round(c + (tc - c) * t)
  const v = (n: number) => n.toString(16).padStart(2, '0')
  return `#${v(to(r, target[0]))}${v(to(g, target[1]))}${v(to(b, target[2]))}`
}

/** 应用主题色到 Element Plus CSS 变量（含 light-3/5/7/8/9 与 dark-2） */
export function applyThemeSuffix(primary: string) {
  const root = document.documentElement
  root.style.setProperty('--el-color-primary', primary)
  const steps: [number, number][] = [
    [3, 0.3], [5, 0.5], [7, 0.7], [8, 0.8], [9, 0.9],
  ]
  steps.forEach(([n, t]) => {
    root.style.setProperty(`--el-color-primary-light-${n}`, mix(primary, [255, 255, 255], t))
  })
  root.style.setProperty('--el-color-primary-dark-2', mix(primary, [0, 0, 0], 0.2))
}

export const useSettingsStore = defineStore('settings', {
  state: () => ({
    ...DEFAULT_SETTINGS,
    loaded: false,
  }),
  actions: {
    /** 应用当前设置到 DOM（主题变量 / 侧边栏变量 / 页面标题） */
    apply() {
      applyThemeSuffix(this.theme_primary || DEFAULT_SETTINGS.theme_primary)
      const root = document.documentElement
      root.style.setProperty('--app-aside-bg', this.aside_bg || DEFAULT_SETTINGS.aside_bg)
      root.style.setProperty('--app-aside-text', this.aside_text || DEFAULT_SETTINGS.aside_text)
      document.title = this.login_title || DEFAULT_SETTINGS.login_title
    },
    /** 从后端拉取公开设置（无需登录），失败时保持默认 */
    async load() {
      try {
        const data: any = await getPublicSettings()
        this.site_name = data.site_name || DEFAULT_SETTINGS.site_name
        this.login_title = data.login_title || DEFAULT_SETTINGS.login_title
        this.theme_primary = data.theme_primary || DEFAULT_SETTINGS.theme_primary
        this.aside_bg = data.aside_bg || DEFAULT_SETTINGS.aside_bg
        this.aside_text = data.aside_text || DEFAULT_SETTINGS.aside_text
      } catch {
        // 忽略：使用默认值
      }
      this.apply()
      this.loaded = true
    },
    /** 管理端保存后同步本地 */
    setAll(data: Partial<AppSettings>) {
      if (data.site_name) this.site_name = data.site_name
      if (data.login_title) this.login_title = data.login_title
      if (data.theme_primary) this.theme_primary = data.theme_primary
      if (data.aside_bg) this.aside_bg = data.aside_bg
      if (data.aside_text) this.aside_text = data.aside_text
      this.apply()
    },
  },
})
