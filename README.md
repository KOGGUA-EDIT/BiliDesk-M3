# BiliDesk-Q

基于 [ABING1111/BiliDesk](https://github.com/ABING1111/BiliDesk) 功能完整重写的纯 Rust 哔哩哔哩第三方桌面客户端。

技术栈：**Rust · egui (`eframe` + OpenGL) · `libmpv`**

## 架构设计（接口与 UI 彻底解耦）

为了让后续大改 **Material Design 3 (MD3)** 视觉与动效时**完全不需要动后端接口和播放器代码**，项目采用四层独立 Cargo Workspace：

```text
crates/
├── bili-api/        # 纯 B 站 HTTP/WS 接口层（WBI 签名、扫码登录、全量 API、直播弹幕 WS、SponsorBlock、DASH 下载），零 UI 依赖
├── bili-core/       # 纯业务逻辑层（配置、快捷键、弹幕排版引擎、续播/连播/长按倍速策略、链接解析、本地缓存扫描），零 UI 依赖
├── bili-mpv/        # 纯 libmpv-2.dll 动态加载与控制层（OpenGL FBO 渲染、DASH 音视频双流、听视频模式），零 egui 依赖
└── bilidesk-app/    # 纯 egui 表现层
    ├── src/theme/   # MD3 颜色/圆角/间距 Token（后续大改 MD3 样式的核心入口）
    ├── src/video/   # OpenGL FBO + WGL 桥接，将 libmpv 视频直出到 egui 任意矩形区域
    ├── src/state/   # Tokio 异步命令/事件桥接，UI 线程永不阻塞
    └── src/ui/      # 首页、动态、分区、搜索、番剧、我的、历史、收藏、稍后再看、缓存、订阅、消息、空间、设置、独立播放器窗口
```

## 运行与构建

1. 确保 `libs/libmpv-2.dll` 存在（构建脚本 `crates/bilidesk-app/build.rs` 会自动将其复制到 `target/<profile>/` 输出目录）。
2. 运行单元测试：
   ```powershell
   cargo test --workspace
   ```
3. 启动客户端：
   ```powershell
   cargo run --release
   ```

## 开源协议

GPL-3.0-or-later
