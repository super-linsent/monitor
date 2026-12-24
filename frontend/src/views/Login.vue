<template>
  <div class="login-page">
    <!-- 背景层：网格 / 光晕 / 粒子星网 / 扫描线 -->
    <div class="bg-grid" />
    <div class="bg-glow bg-glow-1" />
    <div class="bg-glow bg-glow-2" />
    <canvas ref="canvasRef" class="bg-canvas" />
    <div class="bg-scanline" />
    <div class="bg-vignette" />

    <div class="content">
      <!-- 左侧品牌区 -->
      <div class="hero">
        <div class="hero-badge">
          <span class="pulse-dot" />
          <span>INTELLIGENT OPS PLATFORM</span>
        </div>
        <h1 class="hero-title">
          <span class="hero-title-glow">{{ settings.login_title }}</span>
        </h1>
        <p class="hero-sub">无 Agent 轻量采集 · SNMP v2c / v3 轮询 · AI 智能运维助手</p>

        <div class="hero-stats">
          <div class="stat-item">
            <span class="stat-num">SSH</span>
            <span class="stat-label">实时终端</span>
          </div>
          <div class="stat-divider" />
          <div class="stat-item">
            <span class="stat-num">SNMP</span>
            <span class="stat-label">多厂商模板</span>
          </div>
          <div class="stat-divider" />
          <div class="stat-item">
            <span class="stat-num">RBAC</span>
            <span class="stat-label">按钮级权限</span>
          </div>
        </div>

        <div class="hero-terminal">
          <div class="term-head">
            <span class="term-dot red" /><span class="term-dot yellow" /><span class="term-dot green" />
            <span class="term-title">system-monitor</span>
          </div>
          <div class="term-body">
            <div v-for="(line, i) in termLines" :key="i" class="term-line" :style="{ animationDelay: `${i * 0.35}s` }">
              <span class="term-prompt">$</span>
              <span class="term-text">{{ line }}</span>
              <span v-if="i === termLines.length - 1" class="term-cursor" />
            </div>
          </div>
        </div>
      </div>

      <!-- 右侧登录卡片 -->
      <div class="login-panel">
        <div class="login-card">
          <div class="card-corner tl" /><div class="card-corner tr" />
          <div class="card-corner bl" /><div class="card-corner br" />

          <div class="card-head">
            <div class="card-logo">
              <el-icon :size="22"><Monitor /></el-icon>
            </div>
            <div>
              <div class="card-title">身份认证</div>
              <div class="card-subtitle">SECURE ACCESS · SIGN IN</div>
            </div>
          </div>

          <el-form :model="form" class="login-form" @keyup.enter="onLogin">
            <el-form-item>
              <el-input v-model="form.username" placeholder="用户名" size="large" class="tech-input">
                <template #prefix><el-icon><User /></el-icon></template>
              </el-input>
            </el-form-item>
            <el-form-item>
              <el-input v-model="form.password" type="password" placeholder="密码" size="large" show-password class="tech-input">
                <template #prefix><el-icon><Lock /></el-icon></template>
              </el-input>
            </el-form-item>

            <div class="login-options">
              <span class="opt-hint"><span class="pulse-dot small" />安全加密传输</span>
              <span class="opt-version">v1.1</span>
            </div>

            <el-button class="login-btn" size="large" :loading="loading" @click="onLogin">
              <span v-if="!loading">进入系统</span>
              <span v-else>正在验证身份…</span>
            </el-button>
          </el-form>

          <div class="card-footer">
            <span>澜森特设备监控系统</span>
            <span class="footer-sep" />
            <span>LST MONITOR</span>
          </div>
        </div>

        <div class="panel-status">
          <span class="pulse-dot small" />
          <span>SYSTEM ONLINE</span>
          <span class="status-bar"><i /><i /><i /><i /><i /></span>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { login } from '../api'
import { useAuthStore } from '../stores/auth'
import { useSettingsStore } from '../stores/settings'
import { firstMenuPath } from '../router'

const router = useRouter()
const store = useAuthStore()
const settings = useSettingsStore()
const loading = ref(false)
const form = reactive({ username: '', password: '' })

const termLines = [
  'monitor --collect ssh,snmp',
  'probe devices ... 20 online',
  'template match: linux-net-snmp',
  'ai assistant ready',
]

async function onLogin() {
  if (!form.username || !form.password) {
    ElMessage.warning('请输入用户名和密码')
    return
  }
  loading.value = true
  try {
    const data: any = await login(form)
    store.setToken(data.token)
    await store.loadProfile()
    router.push(firstMenuPath())
  } finally {
    loading.value = false
  }
}

/* ---------- 粒子星网背景 ---------- */
const canvasRef = ref<HTMLCanvasElement | null>(null)
let raf = 0
let stopAnim = false
let cleanupCanvas: (() => void) | null = null

function readCssColor(varName: string, fallback: string): [number, number, number] {
  try {
    const raw = getComputedStyle(document.documentElement).getPropertyValue(varName).trim()
    const hex = raw.replace('#', '')
    if (/^[0-9a-fA-F]{6}$/.test(hex)) {
      return [parseInt(hex.slice(0, 2), 16), parseInt(hex.slice(2, 4), 16), parseInt(hex.slice(4, 6), 16)]
    }
  } catch { /* ignore */ }
  return fallback
}

onMounted(() => {
  const canvas = canvasRef.value
  if (!canvas) return
  const reduceMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
  if (reduceMotion) return

  const ctx = canvas.getContext('2d')
  if (!ctx) return

  let w = 0
  let h = 0
  let dpr = 1
  const primary = readCssColor('--el-color-primary', [64, 158, 255])

  interface P { x: number; y: number; vx: number; vy: number; r: number }
  let points: P[] = []

  const resize = () => {
    dpr = Math.min(window.devicePixelRatio || 1, 2)
    w = canvas.clientWidth
    h = canvas.clientHeight
    canvas.width = Math.floor(w * dpr)
    canvas.height = Math.floor(h * dpr)
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
    const count = Math.min(90, Math.max(36, Math.floor((w * h) / 26000)))
    points = Array.from({ length: count }, () => ({
      x: Math.random() * w,
      y: Math.random() * h,
      vx: (Math.random() - 0.5) * 0.35,
      vy: (Math.random() - 0.5) * 0.35,
      r: Math.random() * 1.6 + 0.6,
    }))
  }

  const draw = () => {
    if (stopAnim) return
    ctx.clearRect(0, 0, w, h)
    const [r, g, b] = primary
    const linkDist = Math.min(170, Math.max(110, w / 10))

    for (const p of points) {
      p.x += p.vx
      p.y += p.vy
      if (p.x < 0) p.x = w
      if (p.x > w) p.x = 0
      if (p.y < 0) p.y = h
      if (p.y > h) p.y = 0
    }
    // 连线
    for (let i = 0; i < points.length; i++) {
      for (let j = i + 1; j < points.length; j++) {
        const a = points[i]
        const c = points[j]
        const dx = a.x - c.x
        const dy = a.y - c.y
        const d = Math.hypot(dx, dy)
        if (d < linkDist) {
          const alpha = (1 - d / linkDist) * 0.22
          ctx.strokeStyle = `rgba(${r},${g},${b},${alpha})`
          ctx.lineWidth = 0.7
          ctx.beginPath()
          ctx.moveTo(a.x, a.y)
          ctx.lineTo(c.x, c.y)
          ctx.stroke()
        }
      }
    }
    // 节点
    for (const p of points) {
      ctx.beginPath()
      ctx.fillStyle = `rgba(${r},${g},${b},0.75)`
      ctx.arc(p.x, p.y, p.r, 0, Math.PI * 2)
      ctx.fill()
      // 光晕
      const grad = ctx.createRadialGradient(p.x, p.y, 0, p.x, p.y, p.r * 6)
      grad.addColorStop(0, `rgba(${r},${g},${b},0.28)`)
      grad.addColorStop(1, `rgba(${r},${g},${b},0)`)
      ctx.fillStyle = grad
      ctx.beginPath()
      ctx.arc(p.x, p.y, p.r * 6, 0, Math.PI * 2)
      ctx.fill()
    }
    raf = requestAnimationFrame(draw)
  }

  resize()
  window.addEventListener('resize', resize)
  raf = requestAnimationFrame(draw)
  cleanupCanvas = () => {
    stopAnim = true
    cancelAnimationFrame(raf)
    window.removeEventListener('resize', resize)
  }
})

onBeforeUnmount(() => {
  cleanupCanvas?.()
})
</script>

<style scoped>
/* ================= 基础版式 ================= */
.login-page {
  position: relative;
  min-height: 100vh;
  overflow: hidden;
  display: flex;
  align-items: center;
  justify-content: center;
  background:
    radial-gradient(1200px 600px at 15% 10%, color-mix(in srgb, var(--el-color-primary, #409eff) 22%, transparent), transparent 60%),
    radial-gradient(900px 600px at 85% 90%, color-mix(in srgb, var(--app-aside-bg, #1f2d3d) 60%, #000 40%), transparent 65%),
    linear-gradient(160deg, #050b18 0%, #071226 45%, #0a1a33 100%);
  color: #e6f0ff;
  font-family: "PingFang SC", "Microsoft YaHei", system-ui, -apple-system, sans-serif;
}

/* 背景网格（透视地面感） */
.bg-grid {
  position: absolute;
  inset: 0;
  background-image:
    linear-gradient(rgba(120, 190, 255, 0.07) 1px, transparent 1px),
    linear-gradient(90deg, rgba(120, 190, 255, 0.07) 1px, transparent 1px);
  background-size: 46px 46px;
  mask-image: radial-gradient(ellipse 75% 65% at 50% 45%, #000 30%, transparent 100%);
  -webkit-mask-image: radial-gradient(ellipse 75% 65% at 50% 45%, #000 30%, transparent 100%);
  animation: gridDrift 24s linear infinite;
  pointer-events: none;
}
@keyframes gridDrift {
  from { background-position: 0 0, 0 0; }
  to { background-position: 0 46px, 46px 0; }
}

/* 光晕 */
.bg-glow {
  position: absolute;
  border-radius: 50%;
  filter: blur(90px);
  opacity: 0.55;
  pointer-events: none;
  animation: glowFloat 14s ease-in-out infinite alternate;
}
.bg-glow-1 {
  width: 520px; height: 520px;
  left: -120px; top: -140px;
  background: var(--el-color-primary, #409eff);
  opacity: 0.28;
}
.bg-glow-2 {
  width: 460px; height: 460px;
  right: -100px; bottom: -140px;
  background: #7b5cff;
  opacity: 0.2;
  animation-delay: -6s;
}
@keyframes glowFloat {
  from { transform: translate3d(0, 0, 0) scale(1); }
  to { transform: translate3d(30px, 26px, 0) scale(1.08); }
}

.bg-canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  pointer-events: none;
}

/* 扫描线 */
.bg-scanline {
  position: absolute;
  left: 0; right: 0;
  height: 160px;
  background: linear-gradient(180deg, transparent, color-mix(in srgb, var(--el-color-primary, #409eff) 10%, transparent), transparent);
  animation: scan 7s linear infinite;
  pointer-events: none;
  mix-blend-mode: screen;
}
@keyframes scan {
  0% { top: -180px; opacity: 0; }
  15% { opacity: 0.9; }
  85% { opacity: 0.9; }
  100% { top: 105%; opacity: 0; }
}

.bg-vignette {
  position: absolute;
  inset: 0;
  background: radial-gradient(ellipse at center, transparent 55%, rgba(0, 0, 0, 0.55) 100%);
  pointer-events: none;
}

/* ================= 内容布局 ================= */
.content {
  position: relative;
  z-index: 2;
  width: min(1120px, 92vw);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 48px;
}

/* ---------- 左侧 hero ---------- */
.hero {
  flex: 1 1 auto;
  min-width: 0;
  max-width: 560px;
  animation: riseIn 0.8s cubic-bezier(0.2, 0.7, 0.2, 1) both;
}
.hero-badge {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 5px 12px;
  font-size: 11px;
  letter-spacing: 2.2px;
  color: color-mix(in srgb, var(--el-color-primary, #409eff) 70%, #fff 30%);
  border: 1px solid color-mix(in srgb, var(--el-color-primary, #409eff) 35%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--el-color-primary, #409eff) 10%, transparent);
  backdrop-filter: blur(6px);
}
.hero-title {
  margin: 22px 0 12px;
  font-size: clamp(30px, 4.2vw, 48px);
  font-weight: 800;
  letter-spacing: 2px;
  line-height: 1.2;
}
.hero-title-glow {
  background: linear-gradient(100deg, #ffffff 0%, color-mix(in srgb, var(--el-color-primary, #409eff) 65%, #fff 35%) 45%, #c9d8ff 100%);
  -webkit-background-clip: text;
  background-clip: text;
  color: transparent;
  filter: drop-shadow(0 0 22px color-mix(in srgb, var(--el-color-primary, #409eff) 40%, transparent));
}
.hero-sub {
  margin: 0 0 30px;
  font-size: 14px;
  letter-spacing: 0.6px;
  color: #8ea9cc;
}

.hero-stats {
  display: flex;
  align-items: center;
  gap: 22px;
  margin-bottom: 30px;
  padding: 16px 20px;
  border: 1px solid rgba(120, 180, 255, 0.16);
  border-radius: 14px;
  background: rgba(12, 26, 48, 0.55);
  backdrop-filter: blur(10px);
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.05);
}
.stat-item { display: flex; flex-direction: column; gap: 3px; }
.stat-num {
  font-size: 17px;
  font-weight: 700;
  letter-spacing: 1.5px;
  color: color-mix(in srgb, var(--el-color-primary, #409eff) 75%, #fff 25%);
  font-family: ui-monospace, "Cascadia Code", Consolas, monospace;
}
.stat-label { font-size: 11px; color: #7f97b8; letter-spacing: 1px; }
.stat-divider { width: 1px; height: 28px; background: rgba(120, 180, 255, 0.18); }

/* 终端模拟 */
.hero-terminal {
  border: 1px solid rgba(120, 180, 255, 0.16);
  border-radius: 12px;
  background: rgba(6, 14, 28, 0.72);
  overflow: hidden;
  box-shadow: 0 18px 50px rgba(0, 0, 0, 0.45);
  backdrop-filter: blur(8px);
}
.term-head {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 9px 12px;
  background: rgba(120, 180, 255, 0.07);
  border-bottom: 1px solid rgba(120, 180, 255, 0.1);
}
.term-dot { width: 9px; height: 9px; border-radius: 50%; }
.term-dot.red { background: #ff5f57; }
.term-dot.yellow { background: #febc2e; }
.term-dot.green { background: #28c840; }
.term-title { margin-left: 8px; font-size: 11px; color: #6f89ac; letter-spacing: 1px; font-family: ui-monospace, Consolas, monospace; }
.term-body { padding: 12px 16px 14px; min-height: 112px; font-family: ui-monospace, "Cascadia Code", Consolas, monospace; font-size: 12.5px; line-height: 1.9; }
.term-line { display: flex; align-items: center; gap: 8px; opacity: 0; animation: fadeInLine 0.45s ease forwards; }
@keyframes fadeInLine { to { opacity: 1; } }
.term-prompt { color: color-mix(in srgb, var(--el-color-primary, #409eff) 80%, #fff 20%); }
.term-text { color: #9fb7d8; }
.term-cursor {
  display: inline-block;
  width: 7px; height: 14px;
  background: var(--el-color-primary, #409eff);
  animation: blink 1s steps(2, start) infinite;
}
@keyframes blink { 50% { opacity: 0; } }

/* ---------- 右侧登录卡 ---------- */
.login-panel {
  flex: 0 0 auto;
  width: 400px;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
  animation: riseIn 0.8s cubic-bezier(0.2, 0.7, 0.2, 1) 0.12s both;
}
.login-card {
  position: relative;
  width: 100%;
  padding: 30px 30px 22px;
  border-radius: 18px;
  border: 1px solid rgba(120, 180, 255, 0.22);
  background: linear-gradient(165deg, rgba(16, 34, 62, 0.82), rgba(8, 18, 36, 0.86));
  box-shadow:
    0 0 0 1px rgba(120, 180, 255, 0.05) inset,
    0 30px 70px rgba(0, 0, 0, 0.55),
    0 0 60px color-mix(in srgb, var(--el-color-primary, #409eff) 14%, transparent);
  backdrop-filter: blur(18px) saturate(140%);
}
.login-card::before {
  content: '';
  position: absolute;
  inset: -1px;
  border-radius: 18px;
  padding: 1px;
  background: linear-gradient(140deg, color-mix(in srgb, var(--el-color-primary, #409eff) 55%, transparent), transparent 40%, transparent 62%, color-mix(in srgb, #7b5cff 45%, transparent));
  -webkit-mask: linear-gradient(#000 0 0) content-box, linear-gradient(#000 0 0);
  -webkit-mask-composite: xor;
  mask: linear-gradient(#000 0 0) content-box, linear-gradient(#000 0 0);
  mask-composite: exclude;
  pointer-events: none;
  opacity: 0.75;
}
/* 四角装饰 */
.card-corner {
  position: absolute;
  width: 14px; height: 14px;
  border-color: color-mix(in srgb, var(--el-color-primary, #409eff) 70%, #fff 10%);
  border-style: solid;
  border-width: 0;
  opacity: 0.9;
}
.card-corner.tl { top: 8px; left: 8px; border-top-width: 2px; border-left-width: 2px; border-top-left-radius: 4px; }
.card-corner.tr { top: 8px; right: 8px; border-top-width: 2px; border-right-width: 2px; border-top-right-radius: 4px; }
.card-corner.bl { bottom: 8px; left: 8px; border-bottom-width: 2px; border-left-width: 2px; border-bottom-left-radius: 4px; }
.card-corner.br { bottom: 8px; right: 8px; border-bottom-width: 2px; border-right-width: 2px; border-bottom-right-radius: 4px; }

.card-head { display: flex; align-items: center; gap: 12px; margin-bottom: 22px; }
.card-logo {
  width: 46px; height: 46px;
  display: grid; place-items: center;
  border-radius: 12px;
  color: #fff;
  background: linear-gradient(140deg, var(--el-color-primary, #409eff), color-mix(in srgb, var(--el-color-primary, #409eff) 45%, #7b5cff));
  box-shadow: 0 10px 26px color-mix(in srgb, var(--el-color-primary, #409eff) 40%, transparent);
}
.card-title { font-size: 19px; font-weight: 700; letter-spacing: 2px; color: #f2f8ff; }
.card-subtitle { margin-top: 3px; font-size: 10.5px; letter-spacing: 2.2px; color: #6d8bb0; }

/* 输入框暗色科技风 */
.login-form :deep(.el-form-item) { margin-bottom: 16px; }
.login-form :deep(.el-input__wrapper) {
  background: rgba(8, 18, 36, 0.72);
  box-shadow: 0 0 0 1px rgba(120, 180, 255, 0.16) inset !important;
  border-radius: 10px;
  padding: 4px 12px;
  transition: box-shadow 0.2s, background 0.2s;
}
.login-form :deep(.el-input__wrapper:hover) {
  box-shadow: 0 0 0 1px rgba(120, 180, 255, 0.34) inset !important;
}
.login-form :deep(.el-input__wrapper.is-focus) {
  background: rgba(10, 24, 48, 0.9);
  box-shadow:
    0 0 0 1px color-mix(in srgb, var(--el-color-primary, #409eff) 70%, transparent) inset,
    0 0 0 4px color-mix(in srgb, var(--el-color-primary, #409eff) 14%, transparent) !important;
}
.login-form :deep(.el-input__inner) {
  color: #e8f2ff;
  height: 40px;
  font-size: 14px;
  letter-spacing: 0.5px;
}
.login-form :deep(.el-input__inner::placeholder) { color: #5f7a9c; }
.login-form :deep(.el-input__prefix) { color: #6e8db3; }
.login-form :deep(.el-input__prefix-inner > :last-child) { margin-right: 6px; }
.login-form :deep(.el-input__suffix) { color: #6e8db3; }

.login-options {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin: 2px 2px 16px;
}
.opt-hint { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: #7d97ba; letter-spacing: 0.5px; }
.opt-version { font-size: 11px; letter-spacing: 1.2px; color: #5d7a9e; font-family: ui-monospace, Consolas, monospace; }

/* 登录按钮：渐变 + 扫光 */
.login-btn {
  position: relative;
  width: 100%;
  height: 46px;
  border: none;
  border-radius: 10px;
  font-size: 15px;
  font-weight: 600;
  letter-spacing: 3px;
  color: #fff;
  background: linear-gradient(100deg, var(--el-color-primary, #409eff), color-mix(in srgb, var(--el-color-primary, #409eff) 55%, #7b5cff));
  box-shadow:
    0 12px 28px color-mix(in srgb, var(--el-color-primary, #409eff) 35%, transparent),
    inset 0 1px 0 rgba(255, 255, 255, 0.35);
  overflow: hidden;
  transition: transform 0.15s, box-shadow 0.2s, filter 0.2s;
}
.login-btn:hover {
  filter: brightness(1.08);
  transform: translateY(-1px);
  box-shadow:
    0 16px 34px color-mix(in srgb, var(--el-color-primary, #409eff) 45%, transparent),
    inset 0 1px 0 rgba(255, 255, 255, 0.35);
}
.login-btn:active { transform: translateY(0); }
.login-btn::after {
  content: '';
  position: absolute;
  top: 0; left: -120%;
  width: 60%; height: 100%;
  background: linear-gradient(100deg, transparent, rgba(255, 255, 255, 0.38), transparent);
  animation: btnShine 3.2s ease-in-out infinite;
}
@keyframes btnShine {
  0% { left: -120%; }
  55%, 100% { left: 130%; }
}
.login-btn :deep(span) { display: inline-flex; align-items: center; justify-content: center; gap: 8px; }

.card-footer {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 10px;
  margin-top: 18px;
  padding-top: 14px;
  border-top: 1px dashed rgba(120, 180, 255, 0.16);
  font-size: 11px;
  letter-spacing: 1.2px;
  color: #5c7a9f;
}
.footer-sep { width: 1px; height: 10px; background: rgba(120, 180, 255, 0.25); }

.panel-status {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 10.5px;
  letter-spacing: 2px;
  color: #6f8db3;
  font-family: ui-monospace, Consolas, monospace;
}
.status-bar { display: inline-flex; align-items: flex-end; gap: 2px; margin-left: 4px; }
.status-bar i {
  width: 3px;
  background: color-mix(in srgb, var(--el-color-primary, #409eff) 80%, #fff 20%);
  border-radius: 1px;
  animation: bars 1.1s ease-in-out infinite;
}
.status-bar i:nth-child(1) { height: 5px; animation-delay: 0s; }
.status-bar i:nth-child(2) { height: 8px; animation-delay: 0.12s; }
.status-bar i:nth-child(3) { height: 4px; animation-delay: 0.24s; }
.status-bar i:nth-child(4) { height: 9px; animation-delay: 0.36s; }
.status-bar i:nth-child(5) { height: 6px; animation-delay: 0.48s; }
@keyframes bars { 50% { opacity: 0.3; transform: scaleY(0.55); } }

/* 呼吸圆点 */
.pulse-dot {
  width: 7px; height: 7px;
  border-radius: 50%;
  background: #35e0a1;
  box-shadow: 0 0 0 0 rgba(53, 224, 161, 0.55);
  animation: pulse 2.2s ease-out infinite;
  flex: none;
}
.pulse-dot.small { width: 6px; height: 6px; }
@keyframes pulse {
  0% { box-shadow: 0 0 0 0 rgba(53, 224, 161, 0.55); }
  70% { box-shadow: 0 0 0 8px rgba(53, 224, 161, 0); }
  100% { box-shadow: 0 0 0 0 rgba(53, 224, 161, 0); }
}

@keyframes riseIn {
  from { opacity: 0; transform: translateY(18px); }
  to { opacity: 1; transform: translateY(0); }
}

/* ================= 响应式 ================= */
@media (max-width: 960px) {
  .content { flex-direction: column; justify-content: center; gap: 28px; }
  .hero { max-width: 460px; text-align: center; }
  .hero-stats { justify-content: center; }
  .hero-terminal { display: none; }
  .login-panel { width: min(400px, 92vw); }
}
@media (max-width: 520px) {
  .hero { display: none; }
  .login-card { padding: 24px 20px 18px; }
}
/* 减少动效偏好 */
@media (prefers-reduced-motion: reduce) {
  .bg-grid, .bg-glow, .bg-scanline, .login-btn::after, .status-bar i, .pulse-dot { animation: none !important; }
  .hero, .login-panel { animation: none; }
  .term-line { opacity: 1; }
}
</style>
