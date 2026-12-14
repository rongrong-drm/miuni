# Miuni 0.1.0-beta.2 — 初期测试版

> **几乎不可用，不建议作为日常输入法。**
>
> 这个版本用于展示“模块化混合输入”的理念：中文、日文、英文模块与词典在同一段
> preedit 内竞争、联合分词；不依赖 IBus / Fcitx / Rime 运行时，只面向
> **Wayland + niri**。绝大多数使用流程仍然很粗糙，请只把它当作技术原型。

## 本版重点

- **内置中日词库与五笔词库**：中文内置 MIT 基础词库与万象拼音核心词库（CC BY 4.0），
  五笔默认使用内置水杉输入法 98 五笔词库（GPL-3.0 及上游通知），日文内置全量
  Mozc 词典；安装后无需再导入，`miuni-dict` 仍可用于更新或替换。
- **修复致命键码偏移**：niri 26.04 / smithay 的 `input-method` 键盘抓取发送的是
  未加 8 的 evdev 键码，旧版把它当 XKB 键码读取，导致按 `a` 得到 `u`、Shift 被
  当成 `g`，完全无法输入。现在 xkbcommon 查询使用 `evdev + 8`，virtual keyboard
  透传仍使用原始 evdev 键码。
- **读取真实键盘布局**：不再硬编码 108 键布局，启动日志会打印 niri 下发的
  `keymap ready: layouts [English (US)]`。已在美式 108 键键盘上实测字母、左右
  Shift、数字、F1、方向键、Home/End/PgUp/PgDn/Insert/Delete、小键盘全部数字与
  运算符、`KP_Enter`、Menu、ScrollLock、Pause 等按键。
- **启动冲突提示**：同时运行 fcitx5/ibus 时，niri 会让 Miuni 收到
  `input method unavailable` 并退出。启动前请停止其他输入法，例如
  `pkill -x fcitx5`。

## 能做什么

- 在 niri + 支持 `text-input-v3` 的应用中显示 preedit 和候选窗口。
- 中文全拼 / 自然码双拼、日文罗马字、英文补全的基础组字。
- 中/日/英模块在同一段 preedit 内加权混合（mixed 模式）。
- U 模式（Unicode 码点）与 V 模式（数字/日期/符号）。
- 简繁转换、日文旧字体、中/日分字体候选、配置与词典热重载。
- 个人词库与候选右键菜单。

## 已知问题 / 限制

- **仅支持 Wayland + niri**；不支持 X11、XWayland，也不支持 GNOME/KDE 等其他
  合成器。
- **只测试了美式键盘**；其他布局会按 niri 下发的 keymap 读取，但未验证。
- **同一时间只能运行一个输入法**；fcitx5/ibus 会抢占键盘抓取。
- 中文万象、五笔水杉与日文 Mozc 词库已随应用内置；自定义码表仍可通过
  `zh.wubi.table` 替换内置五笔词库。
- 候选窗口、焦点切换、应用兼容性和输入法协议边界仍有不少粗糙之处。
- **ARM64（aarch64）构建全部未经真机测试**，仅完成交叉编译和链接检查。
  相关文件名带 `-untested`，包内也包含 `UNTESTED-ARM64.txt`。

## 下载与安装

| 格式 | x86_64 | ARM64（未经测试） |
| --- | --- | --- |
| Debian / Ubuntu | `miuni_0.1.0-beta.2_amd64.deb` | `miuni_0.1.0-beta.2_arm64-untested.deb` |
| Fedora / RPM | `miuni-0.1.0-beta.2-1.x86_64.rpm` | `miuni-0.1.0-beta.2-1.aarch64-untested.rpm` |
| Arch Linux | `miuni-0.1.0-beta.2-x86_64.pkg.tar.zst` | `miuni-0.1.0-beta.2-aarch64-untested.pkg.tar.zst` |
| Alpine | `miuni-0.1.0_beta2-x86_64.apk` | `miuni-0.1.0_beta2-aarch64-untested.apk` |
| AppImage | `Miuni-0.1.0-beta.2-x86_64.AppImage` | `Miuni-0.1.0-beta.2-aarch64-untested.AppImage` |
| Flatpak（仅设置前端） | `Miuni-Settings-0.1.0-beta.2-x86_64.flatpak` | 未提供 |

> 发布文件使用 `-beta.2` 命名；deb/rpm 包内记录的版本仍是
> `0.1.0~beta.2`（Debian/RPM 的预发布写法）。

说明：

- **Flatpak 只包含 `miuni-settings` 设置前端**，不包含 `miuni-daemon`。Flatpak
  的沙箱模型不适合直接提供系统级 Wayland 输入法服务。
- **x86_64 AppImage 的入口也是 `miuni-settings`**；ARM64 AppImage 的入口是
  `miuni-daemon`。
- ARM64 包由 x86_64 主机交叉编译，文件名带 `-untested`，包内
  `usr/share/doc/miuni/UNTESTED-ARM64.txt` 有详细说明。

安装示例：

```sh
# Debian / Ubuntu
sudo dpkg -i miuni_0.1.0-beta.2_amd64.deb

# Fedora / RPM
sudo rpm -i miuni-0.1.0-beta.2-1.x86_64.rpm

# Arch Linux
sudo pacman -U miuni-0.1.0-beta.2-x86_64.pkg.tar.zst

# Alpine
sudo apk add --allow-untrusted miuni-0.1.0_beta2-x86_64.apk

# AppImage
chmod +x Miuni-0.1.0-beta.2-x86_64.AppImage
./Miuni-0.1.0-beta.2-x86_64.AppImage

# Flatpak（设置前端）
flatpak install --user Miuni-Settings-0.1.0-beta.2-x86_64.flatpak
```

安装后请先停止 fcitx5/ibus，再启动 `miuni-daemon`。具体运行方式、配置项和
niri 集成说明见仓库 README。

## 校验

每个发布文件都附带在 `SHA256SUMS` 中：

```sh
sha256sum -c SHA256SUMS
```

## 反馈

欢迎通过 GitHub Issues 反馈问题，尤其是：

- niri 版本、发行版、键盘布局；
- 哪些应用能/不能正常使用 `text-input-v3`；
- ARM64 真机测试结果；
- 崩溃日志与复现步骤。
