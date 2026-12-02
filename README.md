<div align="center">

<img src="crates/bilidesk-app/assets/logo.svg" width="120" height="120" alt="BiliDesk-M3 Logo" />

<h1>BiliDesk-M3</h1>

<p><strong>基于 Material Design 3 Expressive 设计语言的纯 Rust 哔哩哔哩跨平台桌面客户端</strong></p>
<p>原生 Vulkan / Metal / DX12 渲染 · libmpv 硬件解码 · 内置实时 AI 神经网络超分（FSRCNNX / Anime4K CNN）</p>

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-blue?style=for-the-badge" alt="License AGPL-3.0" /></a>
  <img src="https://img.shields.io/badge/Rust-2024_Edition-CE422B?style=for-the-badge&logo=rust&logoColor=white" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/GPU-wgpu_(Vulkan_%2F_Metal_%2F_DX12)-7B61FF?style=for-the-badge" alt="wgpu" />
  <img src="https://img.shields.io/badge/Player-libmpv-4CAF50?style=for-the-badge" alt="libmpv" />
  <img src="https://img.shields.io/badge/Platform-Windows_%7C_macOS_%7C_Linux-333333?style=for-the-badge" alt="Cross Platform" />
</p>

<p>
  <a href="#-界面预览">界面预览</a> •
  <a href="#-核心亮点">核心亮点</a> •
  <a href="#-实时-gpu-ai-超分">实时 AI 超分</a> •
  <a href="#-下载与安装">下载与安装</a> •
  <a href="#-从源码构建">源码构建</a>
</p>

</div>

---

## 🖼️ 界面预览

> 截图均采集自 **BiliDesk-M3** 原生实机运行界面（Vulkan 透明无边框圆角窗口 + Material Design 3 Expressive 莫奈动态配色）。

| 首页推荐流（YouTube 风格卡片 + 实时悬停预览） | 独立播放器（弹幕 / 相关推荐 / 实时 GPU AI 超分） |
| :---: | :---: |
| ![首页推荐流](docs/screenshots/home.png) | ![独立播放器](docs/screenshots/player.png) |

<div align="center">
  <img src="docs/screenshots/settings.png" width="88%" alt="设置中心与实时 GPU AI 超分面板" />
  <br />
  <sub>设置中心：莫奈动态取色 · 字体与滚轮定制 · 实时 GPU AI 神经网络超分与 CDN 管理</sub>
</div>

---

## ✨ 核心亮点

<table>
<tr>
<td width="50%" valign="top">

### 🎨 Material Design 3 Expressive 视觉与动效
- **莫奈动态取色**：自定义任意主题色相，全站色阶与单色 SVG Logo 实时联动。
- **物理弹簧动效**：滑块胶囊、圆润涟漪、M3E 八瓣波浪加载器、封面加载淡入、原生图片灯箱缩放与动态评论右向左滑入抽屉。
- **原生透明无边框窗口**：Windows 下纯 `WS_POPUP` + Vulkan 直绘 14px 圆角，零系统边框闪烁与残影。

</td>
<td width="50%" valign="top">

### ⚡ 极致流畅的原生性能
- **纯 Rust 5-Crate 解耦架构**：零 Electron / Chromium 内存开销，冷启动秒开。
- **`libmpv` 独立后台渲染**：支持硬件解码、高码率 DASH 音视频分离、海外 Akamai 403 自动绕行与备用 CDN 无缝回退。
- **流畅播放体验**：高刷弹幕引擎、SponsorBlock 空降助手、按住画面逐帧擦洗、全屏 0.5 秒自动隐藏鼠标与控制栏。

</td>
</tr>
<tr>
<td width="50%" valign="top">

### 🎬 现代信息流与沉浸交互
- **YouTube 风格卡片流**：首页推荐、热门、直播、影视、追番与播放器相关推荐统一视觉语言。
- **实时悬停视频预览**：鼠标悬停卡片即可原地静音/开声预览视频、切换 CC 字幕并拖动底部进度条。
- **原生看图与抽屉评论**：动态图集与评论附图内置无级缩放灯箱；动态评论原地侧滑展开，无需跳转浏览器。

</td>
<td width="50%" valign="top">

### 💬 完整 B 站桌面生态
- **统一评论系统**：视频页与动态抽屉共享同一套评论引擎，支持真实 B 站小表情 / 大表情贴纸渲染、多级楼中楼 YouTube 风格引导线、重点信息自动提取高亮。
- **完备社区功能**：动态流 & UP 主筛选、搜索与历史记录、收藏夹批量管理、稍后再看、私信与互动消息中心。
- **极简 MD3 安装器**：Windows 配套用户级免 UAC 图形安装器，一步完成安装与快捷方式创建。

</td>
</tr>
</table>

---

## 🧠 实时 GPU AI 超分

BiliDesk-M3 直接在 `egui-wgpu`（Vulkan / Metal / DX12）GPU 渲染管线上实现了多 Pass 浮点特征图神经网络推理引擎，**无需安装 Python、CUDA 或 ONNX Runtime**，播放任意视频时可在底部控制栏一键实时切换对比画质：

| 模式 | 类型 | 核心原理 | 适用场景 | 开源协议 |
| :--- | :---: | :--- | :--- | :---: |
| **AI · FSRCNNX x2** | `AI 神经网络` | 14 层真实训练 CNN (`8-0-4-1`) + PReLU + PixelShuffle 2× | 实拍、UP 主视频、游戏录屏、电影 | LGPL-3.0+ |
| **AI · Anime4K CNN x2** | `AI 神经网络` | 9 层真实训练 DenseNet-CReLU CNN (`M`) + Depth-to-Space 2× | 番剧、动画、二次元 | MIT |
| **FSR 1.0** | `传统算法` | AMD FidelityFX EASU 12-tap 方向性重建 + RCAS | 核显 / 低功耗设备低清放大 | MIT |
| **CAS 锐化** | `传统算法` | AMD FidelityFX 局部对比度自适应锐化（零白边过冲） | 1080P+ 原生高码率细节增强 | MIT |
| **Anime4K 梯度** | `传统算法` | 轻量级 Sobel 梯度线条推细 + 边缘对比度恢复 | 低配设备看番剧 | MIT |

> 💡 **智能省电缓存**：AI 神经网络推理按视频帧序列号缓存——仅在 `libmpv` 解码出新画面时触发 GPU 卷积推理，120/144Hz 弹幕与界面重绘直接复用当前超分帧，流畅且低功耗。

---

## 📥 下载与安装

前往 **[GitHub Releases](../../releases)** 下载对应系统的预编译安装包：

| 平台 | 推荐安装包 | 运行前置依赖 |
| :--- | :--- | :--- |
| **Windows (x64)** | `BiliDesk-M3-Setup-Windows-x64.exe`（图形安装器）<br />或 `BiliDesk-M3-Windows-x64-portable.zip`（绿色便携版） | 开箱即用（已内置 `libmpv-2.dll`） |
| **macOS (Apple Silicon)** | `BiliDesk-M3-macOS-arm64.tar.gz`（解压拖入 `/Applications`） | `brew install mpv` |
| **Linux (x86_64)** | `BiliDesk-M3-Linux-x86_64.tar.gz`（含 `.desktop` 启动器与 SVG 图标） | Debian/Ubuntu: `sudo apt install libmpv2` |

> 可通过环境变量 `BILIDESK_LIBMPV_PATH` 手动指定任意自定义 `libmpv` 动态库路径。

### ⚠️ 关于未签名开源构建与本地数据

- **macOS Gatekeeper**：预编译包目前未购买 Apple 商业签名证书，首次打开若提示已损坏或无法验证开发者，请在终端执行：
  ```bash
  xattr -dr com.apple.quarantine /Applications/BiliDesk-M3.app
  ```
- **Windows SmartScreen**：若弹出未知发布者提示，点击「更多信息 → 仍要运行」即可，或按下方指南自行从源码编译。
- **登录凭据存储**：扫码登录后的 B 站凭据（`session.json`）仅保存在本机用户数据目录（`BiliDesk-M3`）中以维持登录与互动功能（macOS / Linux 下自动设为 `0600` 仅当前用户可读）。

---

## 🛠️ 从源码构建

### 1. 环境准备

- [Rust](https://www.rust-lang.org/)（最新 Stable，支持 Rust 2024 edition）
- `libmpv` 动态库：
  - **Windows**：将 `libmpv-2.dll` 放至仓库根目录 `libs/libmpv-2.dll`（`build.rs` 会自动复制到输出目录）
  - **macOS**：`brew install mpv`
  - **Linux (Debian / Ubuntu)**：`sudo apt install libmpv-dev libgtk-3-dev libxkbcommon-dev libwayland-dev pkg-config`

### 2. 编译与测试

```bash
# 运行全部单元测试（含 libmpv 冒烟与 GPU WGSL / AI CNN 前向推理校验）
cargo test --workspace -- --nocapture

# 构建并启动主程序
cargo run --release -p bilidesk-app

# 无头冒烟验证（适合打包 / CI）
./target/release/bilidesk-app --smoke-test

# 构建 Windows MD3 单文件图形安装器（需先编译 release 主程序）
cargo build --release -p bilidesk-installer --features embedded-payload
```

---

## 🏗️ 项目架构

```text
crates/
├── bili-api/            # B 站 Web/App 接口、WBI 签名、DASH / 直播流与表情包数据模型
├── bili-core/           # 凭据、配置持久化、播放进度、弹幕引擎与 SponsorBlock 核心逻辑
├── bili-mpv/            # 跨平台 libmpv 动态加载、多 CDN 自动回退与软件渲染桥接
├── bilidesk-app/        # egui + wgpu (Vulkan/Metal/DX12) M3E 主界面与实时 GPU AI 超分管线
└── bilidesk-installer/  # Windows 极简 MD3 图形安装器
```

---

## 🙏 致谢

- 灵感与功能参考源自 [ABING1111/BiliDesk](https://github.com/ABING1111/BiliDesk)
- 界面设计遵循 [Material Design 3 Expressive](https://m3.material.io/)
- 实时 AI / GPU 超分着色器权重与算法移植自开源项目 [igv/FSRCNN-TensorFlow](https://github.com/igv/FSRCNN-TensorFlow)（LGPL-3.0+）、[bloc97/Anime4K](https://github.com/bloc97/Anime4K)（MIT）与 AMD FidelityFX CAS / FSR 1.0（MIT）

## 📄 开源协议

本项目采用 **[GNU Affero General Public License v3.0 (AGPL-3.0)](LICENSE)** 协议开源。
