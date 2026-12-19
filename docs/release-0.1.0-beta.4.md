# Miuni 0.1.0-beta.4 — Beta 发行版

本版新增 XWayland / XIM 支持，并带来词典、解码与渲染性能优化，同步更新
设置前端与文档。

## 本版重点

- **XWayland / XIM 适配**：守护进程内置纯 Rust 的 XIM 服务端，不依赖
  fcitx/ibus，GTK3、Xlib 与 Electron/Chromium 等 XIM 客户端可直接使用
  （`XMODIFIERS=@im=miuni`，GTK3 另设 `GTK_IM_MODULE=xim`）。XIM 候选窗
  按需创建，复用 Material 3 主题、中/日字体与分数缩放，支持鼠标点选、
  右键菜单与滚轮；Position/Nothing 风格下同时绘制 preedit。
- **对 Wayland 性能友好**：仅在存在 `DISPLAY` 时懒连接 X11，纯 Wayland
  会话不创建 X11 连接、线程或定时器；X11 socket 并入现有 `poll()` 循环，
  Wayland 唤醒时不会发起 X11 读操作；断开后指数退避重连，同名 XIM 被
  其他输入法占用时不抢占。可用 `--no-xwayland` / `MIUNI_NO_XWAYLAND=1`
  关闭，`--xim-name` / `MIUNI_XIM_NAME` 修改服务器名。
- **输入法性能与内存**：词典改为紧凑的 code-indexed arena 存储，支持并行
  解析与排序、`Arc` 共享克隆；格解码复用 scratch 缓冲并在多核上并行分析，
  候选长列表默认保留 256 条（可配至 1024）以便持续翻页。
- **候选渲染**：切换到 `ab_glyph` + `mmap` 字体加载，加入字形/度量缓存，
  避免复制大字体文件到堆内存；XWayland 候选窗按 `Xft.dpi` 做分数缩放。
- **设置前端**：精简概览页与侧边栏文案，更多说明收进 tooltip；语言/按键
  绑定管理、候选颜色与词库页的显示更紧凑。
- **文档与打包**：三语 README 与设计文档补充 XWayland/XIM 说明，打包
  描述同步更新，`composition.max_candidates` 默认值与范围更新为 256
  （1–1024）。

## 已知限制

- 目标环境为 Wayland + niri；XWayland 应用需使用 XIM 协议，Qt5/Qt6 已移除
  XIM 前端，不在支持范围内。不支持独立 X11 会话。
- 同一时间只能运行一个 Wayland 输入法（先停止 fcitx5/ibus）；同名 XIM
  服务器也不要与其它输入法同时占用。
- ARM64（aarch64）构建为交叉编译产物，未经真机测试，文件名带 `-untested`。
- Flatpak 与 x86_64 AppImage 的入口是 `miuni-settings` 设置前端。

## 下载与安装

发布文件附在 GitHub Release 中，并提供 `SHA256SUMS` 校验：

| 格式 | x86_64 | ARM64（未经测试） |
| --- | --- | --- |
| Debian / Ubuntu | `miuni_0.1.0-beta.4_amd64.deb` | `miuni_0.1.0-beta.4_arm64-untested.deb` |
| Fedora / RPM | `miuni-0.1.0-beta.4-1.x86_64.rpm` | `miuni-0.1.0-beta.4-1.aarch64-untested.rpm` |
| Arch Linux | `miuni-0.1.0-beta.4-x86_64.pkg.tar.zst` | `miuni-0.1.0-beta.4-aarch64-untested.pkg.tar.zst` |
| Alpine | `miuni-0.1.0_beta4-x86_64.apk` | `miuni-0.1.0_beta4-aarch64-untested.apk` |
| AppImage | `Miuni-0.1.0-beta.4-x86_64.AppImage` | `Miuni-0.1.0-beta.4-aarch64-untested.AppImage` |
| Flatpak（设置前端） | `Miuni-Settings-0.1.0-beta.4-x86_64.flatpak` | 未提供 |

```sh
sha256sum -c SHA256SUMS

sudo dpkg -i miuni_0.1.0-beta.4_amd64.deb
sudo rpm -i miuni-0.1.0-beta.4-1.x86_64.rpm
sudo pacman -U miuni-0.1.0-beta.4-x86_64.pkg.tar.zst
sudo apk add --allow-untrusted miuni-0.1.0_beta4-x86_64.apk
chmod +x Miuni-0.1.0-beta.4-x86_64.AppImage && ./Miuni-0.1.0-beta.4-x86_64.AppImage
flatpak install --user Miuni-Settings-0.1.0-beta.4-x86_64.flatpak
```
