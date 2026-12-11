# 澜森特设备监控系统

设备监控与 AI 运维助手系统（Rust + Vue 3 + MySQL）。

## 目录结构

```
monitor/
├─ docs/详细设计文档.md      # 详细设计文档
├─ backend/                  # Rust 后端 (Axum + russh + sqlx)
│  ├─ sql/init.sql           # 数据库初始化脚本（含 RBAC 种子数据）
│  ├─ config.toml            # 运行配置（数据库/JWT/加密密钥等）
│  └─ src/...
└─ frontend/                 # Vue 3 前端 (Vite + Element Plus + xterm.js + ECharts)
```

## 快速开始

### 1. 初始化数据库

使用本地 MySQL（root/root）：

```bash
mysql -uroot -proot < backend/sql/init.sql
```

脚本会创建 `lst_monitor` 库、全部表结构和 RBAC 种子数据（admin/operator/viewer 角色、
全部按钮级权限码）。默认账号 `admin / admin123`（后端启动时也会自动确保该账号存在）。

### 2. 启动后端

本机（无 Visual Studio Build Tools）使用 GNU 工具链 + llvm-mingw 构建：

```bash
cd backend
# 一次性准备（已完成）：
#   rustup toolchain install stable-x86_64-pc-windows-gnu
#   rustup target add x86_64-pc-windows-gnullvm --toolchain stable-x86_64-pc-windows-gnu
#   下载 llvm-mingw 解压至 C:\Users\lgy13\opt\llvm-mingw-20261202-msvcrt-x86_64
export PATH="/c/Users/lgy13/opt/llvm-mingw-20261202-msvcrt-x86_64/bin:$HOME/.cargo/bin:$PATH"
cargo build --target x86_64-pc-windows-gnullvm

# 运行（配置文件在 backend/config.toml）
LST_CONFIG="D:\rust_project\monitor\backend\config.toml" \
  ./target/x86_64-pc-windows-gnullvm/debug/lst-monitor-backend.exe
# 监听 0.0.0.0:8080
```

### 3. 启动前端

```bash
cd frontend
npm install
npm run dev
# 打开 http://localhost:5173，已配置 /api 与 /ws 代理到 8080
```

### 4. 生产部署

```bash
cd frontend && npm run build   # 产物在 dist/
```

将 `dist/` 交给任意静态服务器，并把 `/api`、`/ws` 反向代理到后端 8080 端口。

## 使用流程

1. 用 `admin / admin123` 登录（建议在右上角修改密码）。
2. 「设备管理」→ 新增设备：采集方式可选 **SSH**（Linux /proc，需配置 SSH 凭据：密码或私钥，加密存储不可回读）或 **SNMP 轮询**（无需 SSH，设备启用 snmpd 并填 community 即可，加密存储）。
3. 首次 SSH 连接成功后自动探测操作系统类型；也可手动标注（Linux 设备才开放 IP 管理）。
4. 「设备概览」一键探测 → 查看在线/离线/认证失败状态。
5. 进入设备「监控」页：实时指标（WS 推送、刷新间隔可调）、趋势图、xterm 终端、AI 排查面板。
6. AI 面板首次使用需配置模型（OpenAI 兼容 Base URL / Key / 模型名，Key 加密存储）。
7. 「网络管理」：上半区为**本机 IP 管理**（给监控系统部署机自身网口配临时 IP / 收敛，仅部署在 Linux 时执行生效，非 Linux 平台仅入库持久化）；下半区为**设备网口信息**只读查看（Linux 设备）。
8. 「AI 运维」页可查看历史会话并导出 Markdown 排查报告。
9. 「审计日志」支持按设备/会话/时间范围查询。

## 安全要点

- SSH 凭据与 AI API Key 均使用 AES-256-GCM 加密存储，接口永不回传明文。
- AI 生成的命令必经策略层：禁止命令直接拒绝（多次绕过自动暂停会话）；
  写操作默认人工审批（超时视为拒绝）；只读命令自主执行。
- 所有命令输出回传 LLM 前进行正则脱敏（密码/token/私钥块等）。
- IP 管理在后端强制校验设备为 Linux 类型，参数严格校验并以参数数组构造命令防注入。
- 审计日志 append-only，完整记录 AI 命令、策略判定、审批决策与执行摘要。
- 权限管理精确到按钮级：前端 `v-perm` 指令控制显隐/置灰，后端每个接口再强制校验权限码。
