# 轻羽提醒 · 定时提醒与消息推送器

一款常驻系统托盘 / 菜单栏的跨平台轻量桌面提醒推送工具（同时支持 **macOS** 与 **Windows**），基于 **Tauri 2 + Rust + SQLite + React + TypeScript + Vite** 构建。

> **隐私与合规边界声明**
> - 这是一个由用户**主动创建提醒**并发送给**明确确认同意的接收者**的工具。
> - **绝不监控**电脑或手机活动（不采集前台应用、屏幕内容、聊天记录、键盘输入、通讯录或地理位置）。
> - **绝不使用**个人微信非官方协议、Hook、逆向接口、网页自动化或模拟点击，也绝不伪装成“已发送到个人微信”；外部跨设备推送仅使用 **ntfy（公共或自托管）** 与 **企业微信官方授权群机器人 API**。

---

## 一、功能架构概览

1. **小型浮层面板三大主区域**
   - **定时提醒**：设置提醒内容（必填，280 字上限与实时计数）、选择已同意接收者、支持**仅提醒一次**（日期 + 时间）或**每天重复**（同一天可添加、修改、删除多个提醒时间点），明确显示当前本地时区与预计下一次触发时间。
   - **立即发送**：输入消息并选择接收者，发送前展示接收对象、渠道离线能力与卡片预览；内置幂等键防止双击重复发送，并明确区分「**发送成功**」「**渠道未配置**」「**发送失败**」。
   - **已有提醒**：按「全部 / 已启用 / 已暂停 / 已完成」筛选，支持随时**编辑、暂停、恢复、删除**，并展示下次触发时间与最近一次投递结果。
2. **双向同意的接收者与配对**
   - 通过 **24 小时单次有效的一次性配对码 + 邀请链接（`remindpair://v1/...`）** 添加接收者，不支持通过猜测用户名或公开标识骚扰陌生人。
   - 接收者必须明确确认同意后方可投递，且可随时**暂停、取消配对或屏蔽发送者**。
3. **接收端体验与可靠后台调度**
   - 收到提醒时弹出 macOS / Windows 原生系统通知（含发送者、消息内容与时间），面板内提供「**知道了**」与「**稍后提醒**」（默认 **10 分钟**，支持调整）。
   - 支持配置**免打扰时段**（默认 **22:00–08:00**）与**每日最大接收条数 / 每小时发送上限**。
   - 全部核心调度与队列逻辑位于 **Rust 后端 + 本地 SQLite**，关闭主窗口后自动隐藏常驻系统托盘继续准点触发；支持开机自启、夏令时（DST）跳变/回拨处理、系统睡眠唤醒与重启后的错过提醒策略（**立即补发 / 跳过 / 仅桌面通知**），以及最多 3 次指数退避有限重试。

---

## 二、目录结构

```text
companion-reminder/
├── scripts/
│   └── with-rust-env.mjs         # 跨平台自动注入 ~/.cargo/bin 与 macOS CommandLineTools
├── src/
│   ├── app/
│   │   ├── App.tsx               # 小型浮层面板主框架（三大主标签 + 接收者/设置入口）
│   │   └── styles.css            # 简洁温暖配色令牌（含深色模式支持）
│   ├── components/
│   │   ├── InboxAlertBar.tsx     # 接收端横幅（「知道了」与「稍后提醒」操作）
│   │   ├── ConfirmDialog.tsx     # 危险操作二次确认弹窗
│   │   ├── ToggleSwitch.tsx      # 无障碍开关组件
│   │   ├── ToastHost.tsx         # 轻量状态提示条
│   │   └── Icons.tsx             # 统一矢量图标集
│   ├── pages/
│   │   ├── ScheduleTab.tsx       # A. 定时提醒（单次 / 每日多时间段 + 本地时区预览）
│   │   ├── InstantSendTab.tsx    # B. 立即发送（预览 + 防双击幂等 + 状态区分）
│   │   ├── ReminderListTab.tsx   # 已有提醒列表（筛选 / 编辑 / 暂停 / 恢复 / 删除）
│   │   ├── RecipientsTab.tsx     # C. 接收者与一次性配对码管理
│   │   └── SettingsTab.tsx       # D. 渠道凭证、免打扰、错过策略与隐私数据导出/删除
│   ├── platform/                 # 前端跨平台隔离层（含浏览器预览内存桥接）
│   ├── state/useReminderStore.ts # Zustand 状态编排
│   ├── types/index.ts            # 前后端类型契约
│   └── utils/                    # 表单校验、多时间排序去重与单测
└── src-tauri/
    └── src/
        ├── models.rs             # Rust 领域模型定义
        ├── time_calc.rs          # 本地时区、多时间点与夏令时（DST）边界计算引擎
        ├── db.rs                 # SQLite 持久化层（提醒、配对、持久发送队列、收件箱）
        ├── channels.rs           # 统一 DeliveryTransport（系统通知 / ntfy / 企业微信官方接口）
        ├── scheduler.rs          # Rust 常驻调度线程、睡眠恢复、幂等去重与有限退避重试
        ├── secrets.rs            # macOS Keychain / Windows Credential Manager 密钥存储
        ├── export.rs             # 系统保存对话框导出无密钥 JSON
        ├── platform/             # 跨平台通知抽象与 macOS LaunchAgents / Windows 注册表自启
        ├── lib.rs                # Tauri 命令入口与系统托盘菜单
        └── scheduler_tests.rs    # 全链路 Rust 自动化单元测试
```

---

## 三、开发、测试与 macOS / Windows 打包命令

### 环境准备

- **Node.js** >= 20（支持 `pnpm` 或 `npm`）
- **Rust** >= 1.77（通过 `rustup` 安装）
- **macOS**：Xcode Command Line Tools（`xcode-select --install`）
- **Windows**：Visual Studio C++ 生成工具（MSVC）+ WebView2 Runtime（Win10/11 已自带）

### 开发与测试命令

```bash
# 1. 安装依赖
pnpm install

# 2. 启动桌面端开发模式（启动 SQLite + Rust 后台调度 + 浮层面板）
pnpm run tauri:dev

# 3. 运行 TypeScript 严格检查与前端单测
pnpm run typecheck
pnpm test

# 4. 运行 Rust 后端 SQLite / 夏令时 / 调度器 / 配对 / 重试单测
pnpm run test:rust
```

### 生产打包命令

- **macOS 打包**（在 macOS 上执行）：
  ```bash
  pnpm run tauri:build
  ```
  产物位于 `src-tauri/target/release/bundle/macos/轻羽提醒.app` 与 `bundle/dmg/*.dmg`。
- **Windows 打包**（在 Windows 主机上执行，或触发 `.github/workflows/build.yml`）：
  ```bash
  pnpm run tauri:build
  ```
  产物位于 `src-tauri/target/release/bundle/msi/*.msi` 与 `bundle/nsis/*-setup.exe`。

---

## 四、各消息发送渠道说明与所需配置

| 渠道名称 | 当前能否真实发送 | 离线可达性 | 用户需自行配置的内容 |
| :--- | :--- | :--- | :--- |
| **1. App 内与桌面系统通知** | **可直接真实发送**（调用 macOS / Windows 原生系统通知并写入本地收件箱） | 需接收端桌面 App 在线运行（隐藏在托盘即可） | 首次在操作系统通知设置中允许通知权限即可，无需外部账号。 |
| **2. ntfy 手机推送** | **可真实通过 HTTPS 发送与订阅接收** | **支持离线送达**（接收端桌面 App 未运行时，手机 ntfy 客户端仍能实时收到推送） | 默认可使用官方 `https://ntfy.sh` 或填自托管地址；在应用内点击「随机生成」创建 ≥16 位高熵随机 Topic 并在手机 ntfy App 订阅同一 Topic；如自托管开启鉴权，在安全存储中填入 `tk_...` 令牌。 |
| **3. 企业微信官方群机器人** | **可真实通过 HTTPS 调用官方接口发送**（`https://qyapi.weixin.qq.com/cgi-bin/webhook/send`） | **支持离线送达**（由企业微信官方服务端推送至企业微信客户端或关联的企业微信插件） | 需在企业微信内部群添加官方「群机器人」，将生成的 `key` 存入本应用的系统安全存储框中。 |
| *个人微信好友（不支持说明）* | **不提供** | — | 个人微信无官方自动发消息开放接口；本应用严格拒绝非官方协议/Hook/模拟点击，不会伪装成“已发送到个人微信”，请改用 ntfy 或企业微信官方渠道。 |
