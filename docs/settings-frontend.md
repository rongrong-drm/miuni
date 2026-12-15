# Miuni 设置前端（GTK4 + libadwaita）

目标合成器：**niri**，会话：**Wayland only**。应用不申请 X11、不做 XWayland 回退，
不请求窗口定位/置顶/最小化。

- 应用名：Miuni 设置（`miuni-settings`）
- App ID：`io.github.miuni.Settings`
- 源码路径：`apps/miuni-settings`
- 应用类型：输入法开关/配置/词典管理窗口工具；安装包将桌面入口、图标与输入法一起装入 `/usr/share/applications`，并安装 systemd 用户服务 `miuni-daemon.service`
- UI：GTK 4.24, libadwaita 1.10（crate：`gtk4` 0.11 / `libadwaita` 0.9）
- UI 描述：`apps/miuni-settings/resources/ui/*.blp`（Blueprint），构建时由
  `blueprint-compiler` 编译为 GtkBuilder `.ui` 并打包进 GResource；没有安装
  blueprint-compiler 时回退到仓库内已生成的 `.ui`（`resources/ui-prebuilt`）

## 1. 目录结构

```text
apps/miuni-settings/
  Cargo.toml
  build.rs                       # .blp -> .ui，GResource，gettext 域
  src/
    main.rs                      # Wayland 后端强制 + gettext + 启动
    app/
      mod.rs
      application.rs             # AdwApplication、全局 action/accels、样式加载
      window.rs                  # AdwApplicationWindow，侧栏/导航/Toast/对话框
      actions.rs                 # 保存/重载/恢复默认/撤销/关于
    core/                        # 零 gtk 依赖，可单测
      mod.rs
      settings.rs                # SettingsModel：Config + 脏状态 + 校验 + TOML
      value.rs                   # 跨层值类型
      labels.rs                  # 选项标题/分组（纯字符串）
      dictionaries.rs            # 个人词库扫描/词条读取
      diagnostics.rs             # 会话/守护进程诊断数据
    platform/
      mod.rs
      wayland.rs                 # WAYLAND 会话检测、input-method-v2 探针
      process.rs                 # /proc 守护进程检测
      files.rs                   # 原子写、配置路径、打开目录
    ui/
      mod.rs
      context.rs                 # AppContext：controller + Cancellable
      controller.rs              # glib::Object：唯一数据源，changed/toast 信号
      window.rs                  # 窗口模板子类
      page.rs                    # PageHandle 页面注册
      row.rs                     # 设置行通用绑定 helper
      dict_object.rs             # ListStore 元素（词库/词条）
      pages/
        overview.rs
        languages.rs
        chinese.rs
        japanese.rs
        modes.rs
        candidates.rs
        dictionaries.rs
        advanced.rs
  resources/
    ui/*.blp                     # 8 个页面 + 窗口 + 词库详情
    ui-prebuilt/*.ui             # blueprint-compiler 缺失时的回退
    style.css                    # 只用 named colors / libadwaita 变量
    icons/                       # symbolic 图标
    io.github.miuni.Settings.metainfo.xml
    io.github.miuni.Settings.desktop
  po/
    POTFILES
    miuni-settings.pot           # xgettext 生成
```

## 2. 模块与信号流

```text
                       ┌─────────────────────────────┐
   config.toml ──────► │ core::SettingsModel         │
                       │ Config + dirty + issues     │
                       └──────────────┬──────────────┘
                                      │ RefCell
                       ┌──────────────▼──────────────┐
                       │ ui::SettingsController      │  glib::Object
                       │ property: dirty             │
                       │ signals: changed(path),     │
                       │          bulk-changed,      │
                       │          toast(msg, undo),  │
                       │          saved, failed(msg) │
                       └───────┬──────────────┬──────┘
             set_bool/etc.     │              │ changed/bulk
        ┌──────────────────────┘              └─────────────────────┐
        │                                                           │
┌───────▼────────┐   ┌──────────────┐   ┌──────────────┐   ┌────────▼───────┐
│ 设置行 (.blp)  │   │ 页面 refresh │   │ 窗口 Toast   │   │ HeaderBar 状态 │
└────────────────┘   └──────────────┘   └──────────────┘   └────────────────┘

保存：app.save -> validate -> SettingsModel::to_toml
      -> async_channel + std::thread 原子写 -> idle 回主线程 -> saved 信号/Toast
撤销：Ctrl+Z -> SettingsController::undo -> bulk-changed -> 各页 refresh
重载：app.reload -> 重新读文件 -> bulk-changed（脏状态丢弃前先确认）
关闭：无修改直接退出；有未保存修改时弹出“保存并退出 / 不保存 / 取消”，
      保存进行中关闭则等写入完成后自动退出
```

- 所有页面读取同一份 `SettingsModel`，不缓存配置副本。
- UI → 控制器：`set_bool/set_i64/set_f64/set_text/set_list`；控制器做类型/范围校验，
  失败时发 `toast`。
- 控制器 → UI：`changed(path)` 用于外部变更（撤销、重载）；页面自身触发的编辑
  不做无谓回写，避免信号环。
- 所有后台任务（保存、词库扫描、WAYLAND 探针）携带 `gio::Cancellable`；窗口关闭
  时统一 `cancel()`，idle 回调使用 `glib::WeakRef` 防悬垂。

## 3. 页面与 .blp 清单

| 文件 | 页面 | 主要控件 |
| --- | --- | --- |
| `window.blp` | 主窗口 | `AdwApplicationWindow`、`AdwToolbarView`、`AdwHeaderBar`（保存按钮：无修改时禁用）、`AdwOverlaySplitView`、`AdwNavigationView`、`AdwToastOverlay`、`AdwBreakpoint` |
| `overview.blp` | 概览 | `AdwPreferencesPage`、`AdwBanner`、`AdwActionRow`、`AdwSpinner` |
| `languages.blp` | 语言 | `AdwComboRow`、`AdwExpanderRow`、`AdwEntryRow`、`AdwActionRow` |
| `chinese.blp` | 中文 | `AdwSwitchRow`、`AdwComboRow`、`AdwActionRow`（文件选择） |
| `japanese.blp` | 日文 | `AdwComboRow`、`AdwSwitchRow`、`AdwActionRow` |
| `modes.blp` | 输入模式 | `AdwSwitchRow`、`AdwEntryRow` |
| `candidates.blp` | 候选与配色 | `AdwComboRow`、`AdwSpinRow`、`AdwActionRow`、`GtkColorDialogButton` |
| `dictionaries.blp` | 个人词库 | `AdwActionRow`、`GtkListView`、`AdwSwitchRow` |
| `dict-detail.blp` | 词库详情 | `GtkListView` + `GtkSearchEntry` + `AdwNavigationPage` |
| `empty-page.blp` | 空状态 | `AdwStatusPage`（无词库时） |

响应式：

- `AdwOverlaySplitView` 侧栏 240px，内容区自适应；
- `AdwBreakpoint max-width: 600sp`：折叠侧栏、隐藏侧栏、显示汉堡按钮；
- `AdwBreakpoint min-width: 900sp`：展开侧栏、隐藏汉堡；
- 不写 `connect_resize`，所有伸缩交给 libadwaita 断点。

长列表：

- 个人词库列表 `gio::ListStore<DictionaryObject>` + `GtkListView`；
- 词条列表 `gio::ListStore<EntryObject>` + `GtkFilterListModel`（搜索）+ `GtkListView`；
- 行控件是 `#[glib::object_subclass]` + .blp 模板，`SignalListItemFactory` 只做绑定。

## 4. Cargo 依赖与零 X11 证明

```toml
# apps/miuni-settings
gtk = { package = "gtk4", version = "0.11", features = ["v4_10"] }
adw = { package = "libadwaita", version = "0.9", features = ["v1_6"] }
gdk4-wayland = "0.11"                              # 仅 Wayland 后端
glib = "0.22"; gio = "0.22"
miuni-config = { workspace = true }
miuni-settings-core = { workspace = true }         # GTK-free 业务层
wayland-client = { workspace = true }
gettext-rs = { version = "0.7", features = ["gettext-system"] }
anyhow = "1"
async-channel = "2"

# crates/miuni-settings-core（零 GTK，可 miri）
miuni-config, miuni-core, miuni-dict, toml
chrono = { version = "0.4", features = ["clock", "unstable-locales"] }
thiserror = "2"
```

零 X11：

- `gtk4` crate 的依赖表没有 `gdk4-x11`/`x11rb`/`xcb`/`xkeysym`；
- `gdk4-wayland` 只引入 Wayland 协议；
- 应用入口 `gdk::set_allowed_backends(&["wayland"])`；
- CI 断言 `cargo tree | grep -i x11` 为空。

## 4.1 图形化输入法开关

概览页顶部提供“启用 Miuni 输入法”开关，用于直接管理守护进程：

- 打开时立即启动 `miuni-daemon`；若软件包安装的 `/usr/lib/systemd/user/miuni-daemon.service`
  存在且 systemd 用户实例可用，则通过 `systemctl --user enable --now` 启用并持久化；
  否则以后台分离进程启动并写入 XDG 自启动桌面项。
- 关闭时停止守护进程（systemd 或 `SIGTERM`），并关闭自启动。
- 开关状态每 2 秒从 `/proc` 刷新，与外部手动启动/停止的 `miuni-daemon` 保持一致。
- Flatpak 沙箱内无法管理宿主机守护进程，开关会禁用并说明原因。
- 注意：没有 systemd 的 niri 会话若不读取 XDG 自启动，仍需在 niri 配置中使用
  `spawn-at-startup "miuni-daemon"` 让守护进程随会话启动。

## 5. niri / Wayland 约束落实

- 窗口只设置默认尺寸 980×720 与最小 360×420，不定位、不置顶、不 iconify。
- 弹层只用 `AdwAlertDialog` / `GtkPopoverMenu` / `GtkFileDialog` / `GtkColorDialog`。
- 全局快捷键是应用内 `gio::SimpleAction` + accels；niri 侧由用户用
  `spawn "miuni-settings"` 绑定。
- 显示器信息从 `gdk::Display::default().monitors()` 读取，概览页列出每个输出的
  名称/分辨率/缩放，验证多输出不同 scale。
- 非 Wayland：启动时用 `AdwAlertDialog` 提示后退出；`gtk::init` 失败时写 stderr
  并以非零码退出，不 panic。
- 输入法协议能力通过独立 `wayland-client` 连接探测
  `zwp_input_method_manager_v2` / `zwp_text_input_manager_v3`，后台线程执行。
- 个人词库、配置文件全部走 XDG 路径与 GLib 原生 API；目录用
  `gio::AppInfo::launch_default_for_uri`（门户外壳），无 X11 依赖。

## 6. 快捷键

| Action | 快捷键 |
| --- | --- |
| `app.save` | Ctrl+S |
| `app.reload` | Ctrl+R / F5 |
| `app.undo` | Ctrl+Z |
| `app.focus-search` | Ctrl+F |
| `app.toggle-sidebar` | F9 |
| `app.about` | F1 |
| `app.close` / `app.back` | Esc / Alt+← |
| `app.quit` | Ctrl+Q |

## 7. 验证

```sh
cargo build -p miuni-settings
cargo test -p miuni-settings
cargo clippy -p miuni-settings -- -D warnings
cargo fmt --check
test -z "$(cargo tree -p miuni-settings | grep -i x11)"
GDK_BACKEND=wayland cargo run -p miuni-settings
```

启动冒烟测试、内存、首帧耗时与 niri 截图结果见仓库
`docs/settings-frontend-verification.md`（构建后生成）。
