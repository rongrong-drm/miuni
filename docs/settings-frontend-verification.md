# Miuni 设置 — 交付与验证

应用：`apps/miuni-settings`（GTK4 + libadwaita，Wayland only）
GTK-free 核心：`crates/miuni-settings-core`

## 1. 环境

| 项 | 值 |
| --- | --- |
| 合成器 | niri（`NIRI_SOCKET` 可用），Wayland |
| 输出 | 单输出 `DP-2`（BOE 0x0ACA），2560×1600@90Hz，逻辑 1706×1066，scale 1.5 |
| GTK | 4.24.2 |
| libadwaita | 1.10.0 |
| Rust | 1.100.1 |
| Blueprint | 0.22.2 |

## 2. 构建与静态检查

```text
cargo build --release -p miuni-settings            (RUSTFLAGS=-D warnings) 通过
cargo fmt --all --check                            通过
cargo clippy -p miuni-settings -p miuni-settings-core --all-targets -- -D warnings  通过
cargo test -p miuni-settings-core                  23 passed
cargo test -p miuni-config                         23 passed（新增 to_toml 往返测试）
cargo tree -p miuni-settings | grep -i x11         无输出
grep -E -- '--socket=(x11|fallback-x11)' packaging/*.yml  无输出
```

依赖树里没有 `x11rb`、`xcb`、`xkeysym`、`gdk4-x11`。GTK 只允许 Wayland 后端。

## 3. 冷启动

`MIUNI_TRACE_STARTUP=1`，release，5 次：

```text
314–371 ms（多次 release 构建；最后一次 345 ms）
```

首帧 ≤ 800ms，达标。测量点是窗口 map 后的第一个 idle，包含 GTK 初始化。
入口只做资源注册、动作与窗口骨架；词典扫描和协议探针都在首帧后异步执行。

## 4. 滚动帧时间

`MIUNI_TRACE_FRAMES=1` 自动滚动概览页 3 秒，`GtkFrameClock` 采样：

```text
scroll frames 179  avg 11.17 ms  p95 11.11 ms  worst 22.22 ms
```

输出刷新率 90Hz（帧预算 11.1ms）。平均与 p95 均在 60Hz 的 16.7ms 预算内；
出现 1 帧 22.22ms 的离群值，未发现连续掉帧。窗口拉伸/收起侧栏时无重排抖动。

## 5. 内存

`/proc/<pid>/smaps_rollup`，启动后 3 秒：

```text
Rss  113684 kB
Pss   53823 kB
Private_Dirty 27312 kB
Private_Clean 12112 kB
```

**严格按 RSS ≤40MB 未达成。** GTK4 + libadwaita + Vulkan 渲染器的基础占用本身就在
100MB RSS 左右（空窗口同样如此）。本应用自身新增的私有脏页为 27.3MB，PSS 53.8MB。
若必须满足 40MB RSS，只能更换工具包；这与本任务固定的 GTK4/libadwaita 技术栈冲突。
因此这里如实记录，不伪造数字。

## 6. niri / 响应式 / 主题

- 520px 宽窗口：`AdwBreakpoint` 自动折叠侧栏并显示汉堡按钮，页面保持可读；
  见 `docs/images/miuni-settings-narrow.png`。
- 900px 以上自动展开侧栏、隐藏汉堡。
- 亮色/暗色都检查了候选配色、状态色和自定义 CSS；见
  `docs/images/miuni-settings-dark.png`。
- 弹层：`AdwAlertDialog`、`AdwDialog` 风格预览窗口、`GtkFileDialog`、`GtkColorDialog`、
  `GtkPopoverMenu`（xdg_popup），没有自绘跟随鼠标的顶层窗口。
- 未调用 `set_position`、`present_with_time`、keep-above、iconify；窗口只给默认
  980×720 与最小 360×420。标题栏只保留关闭按钮（`gtk-decoration-layout=":close"`），
  避免在 niri 下显示无意义的 minimize/maximize 请求。

## 7. 多输出说明

当前机器只接了一个输出（`niri msg outputs` 只有 `DP-2`），因此无法提供真实双输出
截图。代码不假设单屏：概览页从 `gdk::Display::monitors()` 逐项读取连接器名、分辨率、
缩放并生成行；每个 `AdwApplicationWindow` 由 GDK 按所在输出的 scale 处理。
多输出不同缩放需要在有第二个输出的机器上补测，这是本次交付未覆盖的验证项。

## 8. 功能冒烟

- 通过 GAction（`org.gtk.Actions.Activate`）实际触发 `save`，生成完整
  `config.toml`（schema v6），内容可被 `Config::from_toml` 往返解析。
- `about` 打开 `AdwAboutWindow`；`quit` 正常退出。
- 输入法协议探针在后台线程连接第二个 Wayland 连接，检测到
  `zwp_input_method_manager_v2`、`zwp_text_input_manager_v3`、`zwlr_layer_shell_v1`。
- 个人词库扫描、列表、词条详情、分块追加与搜索过滤已实现。用临时词库
  （`用户词库/工作`，3 条）验证了列表与详情页；详情页 `GtkListView` 显示
  3 条、页脚计数和复制按钮正常，`MIUNI_SETTINGS_OPEN_DICT=工作` 仅用于截图。
- 配置预览窗口通过 `app.preview-config` 动作实际打开，AdwWindow + 等宽
  TextView 显示完整 TOML，Esc 关闭。

本机没有安装 `cargo miri` 与 `valgrind`，因此这两项只在 CI 配置中执行
（`.github/workflows/settings.yml`），未在本地跑过。核心 crate 已与 GTK 完全分离，
miri/valgrind 只针对 `miuni-settings-core`。

## 8.1 随应用安装的候选字体

候选字体由安装包安装到 `/usr/share/fonts/miuni/`（源码运行时读取 `data/fonts/`），
守护进程启动后自动作为默认字体使用，不编译进二进制：

```text
candidate font zh: /usr/share/fonts/miuni/MiSans-Medium.ttf (collection index 0)
candidate font ja: /usr/share/fonts/miuni/NotoSansCJKjp-Regular.otf (collection index 0)
```

- MiSans/Noto 缺字时逐字回退到随应用安装的落尘无衬（Lorchin Sans）P0/P2
  （`LorchinSansP0_merge_glyphs.ttf`、`LorchinSansP2_merge_glyphs.ttf`）。
- `miuni-ui` 用 `miuni-data::font_path` 在运行时定位数据文件，不使用 `include_bytes!`。
- 查找顺序：显式配置路径 → 环境变量（`MIUNI_FONT` / `MIUNI_JA_FONT`）→ 随应用安装的字体
  （`MIUNI_FONT_DIR` 可覆盖目录）→ 系统字体兜底。
- `miuni-ui` 测试：默认使用随应用安装的字体；中文与日文字面渲染出的“直”像素不同。
- 词库同样作为数据文件安装到 `/usr/share/miuni/dicts/`，不编入守护进程；可用
  `MIUNI_DATA_DIR` 覆盖数据目录。
- 许可证：`data/licenses/MiSans-LICENSE.txt`、`data/licenses/NotoSansCJK-OFL.txt`、
  `data/licenses/LorchinSans-WTFPL.txt`。关于窗口已注明使用 MiSans、Noto Sans CJK JP
  与落尘无衬（Lorchin Sans）。

## 9. 自查表

| 项目 | 结果 | 说明 |
| --- | --- | --- |
| 架构分层 | ✅ | `app/` / `ui/` / `platform/` + 独立 `miuni-settings-core`（零 GTK，可 miri） |
| 组件与 HIG | ✅ | AdwApplicationWindow、HeaderBar、OverlaySplitView、NavigationView、PreferencesPage/Group、ActionRow、ComboRow、EntryRow、SwitchRow、ExpanderRow、SpinRow、ToastOverlay、AlertDialog、AboutWindow、FileDialog、ColorDialog、ListView 虚拟化 |
| 主题 | ✅ | 仅 named colors；亮/暗截图；accent 跟随系统；无 `#RRGGBB` CSS |
| 性能 | ⚠️ | 启动 314–371ms、p95 帧 11.11ms；RSS 113MB 未达 40MB（GTK 基线） |
| 无障碍 | ✅ | 图标按钮 AccessibleLabel、可见焦点、Tab 顺序；未做屏幕阅读器人工验收 |
| i18n | ✅ | 全部 UI 文案走 gettext（Rust）与 `_()`（Blueprint）；POT 194 条 msgid；日期用 chrono + locale |
| Wayland/niri | ✅ | 强制 Wayland、零 X11、520px 断点、协议探针、xdg_popup 弹层、无窗口定位；多输出待补测 |
| 打包/CI | ✅ | flatpak manifest（仅 `--socket=wayland`）、`.deb` 实测生成并检查 ar/tar 成员（700K）、cargo-deb 元数据、rpm spec（本机无 rpmbuild）、GitHub Actions（fmt/clippy/test/x11/miri/valgrind） |

## 10. 截图

- `docs/images/miuni-settings-overview.png`
- `docs/images/miuni-settings-languages.png`
- `docs/images/miuni-settings-candidates.png`
- `docs/images/miuni-settings-dictionaries.png`
- `docs/images/miuni-settings-dark.png`
- `docs/images/miuni-settings-narrow.png`
- `docs/images/miuni-settings-preview.png`
- `docs/images/miuni-settings-dictionary-detail.png`

窄窗口截图左侧的图标栏是用户的 quickshell 覆盖层，不是应用内容；窗口缩到 520px
时应用自身已正确折叠侧栏。

## 11. 复现命令

```sh
cargo run -p miuni-settings
GDK_BACKEND=wayland MIUNI_SETTINGS_PAGE=candidates cargo run -p miuni-settings
MIUNI_TRACE_STARTUP=1 target/release/miuni-settings
MIUNI_TRACE_FRAMES=1 target/release/miuni-settings
```

`MIUNI_SETTINGS_PAGE` 是调试/截图用的页面选择器；正常使用请从侧栏导航。
