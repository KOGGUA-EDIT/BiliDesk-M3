# BiliDesk-Q 工作状态与待办交接文档 (`WORK_STATE.md`)

> 更新时间：2026-12-01  
> 仓库路径：`d:\app edit\bilidesk-q`  
> 当前 Git Commit：`33a1aaf` (`master`)  
> 渲染架构：**`eframe 0.31` + `wgpu` (Vulkan)** + **`libmpv` (`MPV_RENDER_API_TYPE_SW` RGBA 纹理直出)**  
> 本地 `libmpv-2.dll`：`libs/libmpv-2.dll`（已通过 `build.rs` 自动拷贝至 `target/<profile>/`）  
> 授权约定：**编译前可直接 `Stop-Process -Name bilidesk-app -Force` 关闭运行中的旧进程，无需再询问用户。**

---

## 1. 已完成里程碑（截至 Commit `33a1aaf`）
- **四层解耦架构**：`bili-api`、`bili-core`、`bili-mpv`（含 `init_software` + `render_to_rgba`）、`bilidesk-app`（`wgpu` Vulkan 透明窗口 + `vismos` 同款 216×216 超椭圆启动放大动画 + 莫奈猫猫图标连贯飞入左上角）。
- **已落地功能与 UI**：MD3 莫奈配色、零描边层级、8 齿齿轮设置图标、左侧栏填充+描边选中态与对称间距、顶栏对齐与三键顺序/悬停隔离、首页固定第 3 行 UP 主头像对齐与播放/弹幕统计、B 站原生 5 键互动栏与长按点赞三连蓄力震动爆发动画、vismos 风格锚定弹层、合集卡片重做、评论头像与内置表情兜底。
- **关键参考路径**：
  - `vismos` 参考项目：`D:\app edit\vismos\crates\app\src\`
  - 本轮用户截图：`C:/Users/koggua/.gemini/antigravity/brain/279598c9-87af-402a-99ac-aeeeb7d89186/.user_uploaded/media_1796064987257_ab0baee7.png`（我的页面问号与方角头像）、`media_1796065592305_3c4512c9.png`（播放器全屏未盖住任务栏）。

---

## 2. 下一轮待执行精修清单（共 16 项，压缩上下文后立即执行）

### A. 「我的」面板与「动态」页重构
1. **「我的」面板去问号、真圆形头像、对称排版**（`crates/bilidesk-app/src/ui/personal.rs`）
   - 替换所有 emoji（`? 历史记录`、`? 我的收藏`、`? 稍后再看`、`? 我的订阅`、`? 离线缓存`、`? 收藏夹`）为纯 `egui::Painter` 矢量图标。
   - 用户头像使用 `paint_circle_avatar`（真圆形裁剪，消除黑色方角底框），整体左右对齐、上下间距对称。
2. **「我的」面板改为水平滑动导航栏（类似左侧栏）**（`ui/personal.rs`、`state/mod.rs`）
   - 将「历史记录 / 我的收藏 / 稍后再看 / 我的订阅 / 离线缓存」排在同一个水平滑动切换栏里（类似 `m3_sliding_tabs` / 左侧栏风格），并在下方直接左右滑动切换对应子面板内容，不再跳页。
3. **「动态」页加入滑动切换动画**（`ui/browse.rs`、`state/mod.rs`）
   - 切换动态 UP 主筛选（全部 / 某位 UP 主）时，内容区加入水平左右对称滑入滑出 + 不透明度渐变动画。
4. **「动态」页「筛选 UP」输入框改为折叠式搜索 UI**（`ui/browse.rs`）
   - 复用顶栏同款的 `m3_expandable_search_bar` 折叠搜索框（默认仅放大镜，点击展开输入）。

### B. 动画、水波纹与性能精修
5. **水波纹抗锯齿 + 严格对齐 UI 边界 + 移除滑动切换栏水波纹**（`theme/components.rs`）
   - `paint_m3_ripple_rounded` 在 `Mesh` 边缘叠加羽化半透明描边消除锯齿，并确保 `clip_rect` 与控件真实绘制矩形（含 `draw_rect` / 圆角半径）完全一致。
   - 从 `m3_nav_rail` 和 `m3_sliding_tabs` 这类已有共享滑动胶囊的控件上**移除水波纹**，仅保留给普通按钮、图标按钮、列表项等。
6. **播放视频时界面动画掉帧优化**（`video/mod.rs`、`ui/player.rs`）
   - 根因：`VideoTextureRenderer::update_and_get` 在 UI 主线程同步调用 `mpv.render_to_rgba`（同步软件缩放 + 像素拷贝 + 1920×1080 大纹理上传），每次阻塞主线程数毫秒，拖慢整个 UI 动画帧率。
   - 修复：
     - 将 `mpv.render_to_rgba` 移至独立后台渲染线程（双缓冲 `Arc<Mutex<Option<VideoFrame>>>`），仅在 `mpv` 回调 `frame_dirty` 触发时按视频真实帧率（如 24/30/60fps）在后台渲染 RGBA，主线程每帧零阻塞只做一次极快指针交换与纹理更新；
     - 合理限制非全屏下的渲染分辨率（与 `video_rect` 匹配且不超过视频源分辨率），大幅降低内存带宽。
7. **简介 ↔ 评论切换时右侧栏内容缩放回弹修复**（`ui/player.rs`）
   - 根因：切换过渡中 `ui.scope_builder(UiBuilder::new().max_rect(in_rect))` 里 `in_rect` 向右平移后被 `content_rect` 裁切或内部 `ScrollArea` 宽度重新计算导致内容瞬间变窄再回弹。
   - 修复：为 `out_rect` / `in_rect` 保持与 `content_rect` 完全相同的宽度（`Rect::from_min_size(pos, content_rect.size())`）且显式 `ui.set_min_width(content_rect.width())`，消除任何宽度缩一下再回弹的抖动！
8. **主页面切换（动态 ↔ 首页等）滚动位置跳变修复**（`ui/mod.rs`、`ui/home.rs`、`ui/browse.rs`）
   - 根因：`ui/mod.rs` 在切换动画期间给 incoming/outgoing 页面包了 `id_salt(("page-in", cur))` / `id_salt(("page-out", prev))`，而动画结束 `t >= 0.999` 时直接渲染 `render_page_body`（没有外层 `id_salt`）！导致 `ScrollArea` 的 `egui::Id` 在动画期间与动画结束后**不一致**——动画中读不到之前保存的滚动偏移（从顶部开始），动画一结束 ID 变回原样就突然瞬间跳到上次滚动位置！
   - 修复：outgoing、incoming 和静止态统一使用相同的稳定 `id_salt(("page-stable", page as usize))`（或 `ScrollArea` 自身用全局固定 `Id::new(("scroll-home", tab))`），保证切换动画全程实时保持真实滚动位置，动画结束零跳变！
9. **抽屉 / 锚定弹层（`render_morph_popup` & 漏斗弹窗）支持无缝打断动画**（`ui/player.rs`、`ui/mod.rs`）
   - 在展开或收起中途再次点击触发按钮或切换其他弹层时，弹簧从当前位置与速度自然反向/接续，且展开中途即可响应点击打断（降低 `.interactable(...)` 门槛或让外部/按钮点击不受 `t_clamped > 0.65` 限制）。

### C. 独立播放器窗口（分页）全屏、边框、开关动画与切换体验
10. **修复打开播放器（分页）窗口闪几下黑色才出现**（`ui/player.rs`）
    - 播放器 `ViewportBuilder` 启用与主窗口一致的 Vulkan 透明/同色首帧初始化，并在 `VideoPrepared` 前先用 `tokens.surface` 填充干净底板与多边形加载器，避免多帧纯黑闪烁。
11. **修复播放器窗口最大化/放大全屏时先以左上角缩 1/2 再恢复正常比例**（`ui/player.rs`、`platform.rs`）
    - 根因：`wgpu` Vulkan Swapchain 在窗口从窗口化切到最大化/全屏时的 1~2 帧过渡期间，旧尺寸表面被 Windows 缩放动画按左上角锚点绘制。
    - 修复：在切换最大化/全屏的过渡帧同步刷新视口与 DWM 属性（必要时使用原生 Win32 `ShowWindow(SW_MAXIMIZE)` / `SetWindowPos` 一次性到位），消除左上角缩 1/2 畸变。
12. **修复播放器底部「全屏」按钮未盖住任务栏、向右扩展且来回点出现蓝边**（`ui/player.rs`、`platform.rs`）
    - 根因：`ViewportCommand::Fullscreen(true)` 对无边框 `winit` secondary viewport 在 Windows 上仅做无边框最大化或被任务栏/DWM 拦截，未真正设置 `WS_POPUP` + 覆盖 `rcMonitor` 全显示器矩形 + `HWND_TOP`！
    - 修复：在 `platform.rs` 增加原生 Win32 `set_window_fullscreen(hwnd, fullscreen)`：全屏时直接设为覆盖目标显示器完整 `rc_monitor`（包含任务栏区域）的 `HWND_TOPMOST`/`HWND_TOP` 无边框全屏，同时强制 `DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE` & `DWMWCP_DONOTROUND`；退出全屏时精准还原之前保存的窗口矩形，彻底消除露任务栏、向右偏移和蓝边！
13. **播放器顶栏左上角新增「回到首页」房子图标按钮**（`ui/player.rs`）
    - 在播放器顶栏左上角（猫猫图标旁）添加 `RailIcon::Home` / `M3Icon::Home` 房子矢量图标按钮，点击后聚焦/唤起主窗口并切回首页。
14. **播放器打开阴影同步 & 关闭同步淡出缩放（不瞬间消失内容）**（`ui/player.rs`、`state/mod.rs`）
    - 打开播放器时：阴影随入场缩放/淡入动画同步显现（不再等动画结束才突然出现阴影）。
    - 点击播放器右上角 `×` 关闭时：不立刻销毁内容，而是先启动约 `180ms` 的关闭缩放+淡出动画（`closing: bool`，内容与阴影/容器一起同步缩小淡出），动画结束后再真正关闭 Viewport 与停止 `mpv`！
15. **播放器快速切换视频时清除旧画面缓存，改为纯色占位 + 加载指示器**（`state/mod.rs`、`video/mod.rs`、`ui/player.rs`）
    - `open_video` / `open_live` 触发切换时立即清空上一视频的纹理帧缓存（`video_renderer.clear()`），在加载期间显示干净的纯色深底 + 居中抗锯齿多边形加载占位，绝不残留上一集旧画面！
16. **综合验证与提交**
    - 编译、实测主窗口 + 播放器窗口 + `cargo test --workspace` 并提交 Git。
