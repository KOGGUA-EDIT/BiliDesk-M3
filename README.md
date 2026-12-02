<div align="center">
  <img src="crates/bilidesk-app/assets/logo.svg" width="128" height="128" alt="BiliDesk-M3 Logo" />
  <h1>BiliDesk-M3</h1>
  <p><strong>基于 Material Design 3 Expressive 设计语言的哔哩哔哩桌面客户端</strong></p>
  <p>拥有美观、快乐的动效与原生 Vulkan + libmpv 性能，致力于打造一个美丽、轻快的应用。</p>

  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-blue.svg?style=flat-square" alt="AGPL-3.0" /></a>
    <img src="https://img.shields.io/badge/Rust-2024-orange.svg?style=flat-square&logo=rust" alt="Rust" />
    <img src="https://img.shields.io/badge/Renderer-Vulkan%20%2F%20wgpu-purple.svg?style=flat-square" alt="Vulkan" />
    <img src="https://img.shields.io/badge/Player-libmpv-green.svg?style=flat-square" alt="libmpv" />
    <img src="https://img.shields.io/badge/Design-Material%203%20Expressive-D0BCFF.svg?style=flat-square" alt="M3E" />
  </p>
</div>

---

## ✨ 特性亮点

- 🎨 **Material Design 3 Expressive 视觉与动效**
  - 莫奈动态取色（含单色阶 SVG Logo 实时跟随主题色相变化）
  - 物理弹簧驱动的滑块胶囊、圆润涟漪反馈、M3E 八瓣波浪多边形加载器
  - 原生无边框透明圆角窗口（Windows 纯 `WS_POPUP` + Vulkan 直绘 14px 圆角，无系统边框闪烁）
- ⚡ **极致流畅的原生性能**
  - 纯 Rust 编写，4-crate 解耦架构（`bili-api` / `bili-core` / `bili-mpv` / `bilidesk-app`）
  - `libmpv` 独立后台渲染线程播放，支持硬解、高码率 DASH、弹幕引擎、空降助手与独立播放器窗口
- 🧩 **完整 B 站桌面端体验**
  - 首页推荐 / 热门 / 直播 / 影视 / 追番、动态流 & 视频卡片墙、搜索与历史记录
  - 个人中心、收藏夹管理、消息中心（私信聊天 / 回复 / @我 / 收到的赞）
  - 评论区支持展开多级楼中楼与 YouTube 风格引导线、网页版同款投币/收藏/缓存弹窗
- 📦 **MD3 极简安装器**
  - 配套独立 `bilidesk-installer`，无繁杂向导，仅保留安装目录与快捷方式选项，用户级静默安装免 UAC 弹窗

---

## 📥 下载与安装

前往右侧 **[Releases](../../releases)** 页面下载对应平台的最新版本（或按下方说明从源码自行构建）：

- **Windows (x64)**：推荐下载 `BiliDesk-M3-Setup-Windows-x64.exe`（MD3 极简图形安装器，已内置 `libmpv-2.dll`），或选择绿色便携版 `.zip`。
- **macOS (Apple Silicon)**：下载 `BiliDesk-M3-macOS-arm64.tar.gz` 并拖入 `/Applications`。
  - **前置依赖**：必须先通过 Homebrew 安装 `mpv`（`brew install mpv`），否则只有界面无法播放画面；也可通过环境变量 `BILIDESK_LIBMPV_PATH` 指定自定义 `libmpv.dylib` 路径。
- **Linux (x86_64)**：下载 `BiliDesk-M3-Linux-x86_64.tar.gz`。
  - **前置依赖**：需安装系统 `libmpv`（如 Debian/Ubuntu：`sudo apt install libmpv2`），或通过 `BILIDESK_LIBMPV_PATH` 指定 `libmpv.so.2` 路径。

### ⚠️ 关于未签名开源构建

本项目的预编译安装包由 GitHub Actions 自动构建，目前**未购买商业代码签名证书**，请结合源码自行决定是否使用：

- **macOS**：首次打开如被 Gatekeeper 拦截，可在终端移除隔离属性后打开：
  ```bash
  xattr -dr com.apple.quarantine /Applications/BiliDesk-M3.app
  ```
- **Windows**：若触发 SmartScreen 提示，可点击「更多信息 → 仍要运行」，或自行从源码编译。
- **登录凭据说明**：扫码登录后的 B 站凭据（`session.json`）会保存在本机用户数据目录（`BiliDesk-M3`）中以维持登录态与互动功能（Unix/macOS 下默认 `0600` 仅当前用户可读）。

---

## 🛠️ 本地从源码构建

### 环境要求

- [Rust](https://www.rust-lang.org/)（支持 Rust 2024 edition）
- `libmpv` 动态库：
  - **Windows**：将 `libmpv-2.dll` 放置于仓库根目录 `libs/libmpv-2.dll`（`build.rs` 会自动复制到输出目录）
  - **macOS**：`brew install mpv`
  - **Linux (Debian/Ubuntu)**：`sudo apt install libmpv-dev libgtk-3-dev libxkbcommon-dev`

### 编译运行

```bash
# 运行主程序
cargo run --release -p bilidesk-app

# 构建 MD3 安装器（内置单文件载荷，需先构建 release 主程序）
cargo build --release -p bilidesk-app
cargo build --release -p bilidesk-installer --features embedded-payload
```

---

## 🏗️ 项目结构

```text
crates/
├── bili-api/            # B 站 Web/App 接口、WBI 签名与数据模型
├── bili-core/           # 凭据、配置、缓存、播放进度、弹幕与空降助手核心逻辑
├── bili-mpv/            # libmpv 动态加载与渲染桥接
├── bilidesk-app/        # egui + wgpu (Vulkan) Material Design 3 Expressive 主界面
└── bilidesk-installer/  # MD3 极简图形安装器
```

---

## 🙏 致谢

- 灵感与功能参考源自 [ABING1111/BiliDesk](https://github.com/ABING1111/BiliDesk)
- 界面设计遵循 [Material Design 3 Expressive](https://m3.material.io/)

## 📄 开源协议

本项目采用 **[GNU Affero General Public License v3.0 (AGPL-3.0)](LICENSE)** 协议开源。
