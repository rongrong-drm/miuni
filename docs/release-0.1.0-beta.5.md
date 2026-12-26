# Miuni 0.1.0-beta.5 — Beta 发行版

本版改进了候选框触发、XIM 输入兼容性和防误触体验，并更新设置前端与文档。

## 本版重点

- **候选框只在输入字母时弹出**：数字和符号不再进入组字缓冲，也不会弹出候选框，
  而是直接交给应用输入；日文模式下的 `'` 和 `-` 同样透传。
- **防误触**：新增 `anti_mistouch.enabled`（默认开启），长按字母或数字键不会
  连续输入；退格、方向键等仍正常连续触发。设置前端“高级”页可开关。
- **XIM 输入默认透传**：XWayland 下的游戏和普通窗口默认把按键原样交给应用，
  不再因整个窗口共用一个输入上下文而在非输入框弹出候选窗。客户端上报文本
  光标位置（spot/area）或使用 Position/Area 输入样式时自动启用组字；
  Wine/Proton 等不上报光标的程序可在输入框内用 `Super+Space` 手动开关，
  组合键会被完整吞掉，不泄露单独的 Super 按键。
- **非聚焦输入上下文隔离**：XIM 只让当前聚焦的输入上下文进入组字流程，
  未聚焦上下文转发的按键原样回显，不触发 preedit 或候选窗。
- **可选 Steam 启动选项管理**：`--steam-auto-config` 或
  `MIUNI_STEAM_AUTO_CONFIG=1`（默认关闭）会幂等扫描 Steam 库和
  `localconfig.vdf`，为已安装及之后新安装的游戏追加
  `XMODIFIERS=@im=none %command%`；`--no-steam-auto-config` /
  `MIUNI_NO_STEAM_AUTO_CONFIG=1` 可强制关闭。
- **不再全局导出 XMODIFIERS**：安装包移除 `/usr/lib/environment.d/90-miuni.conf`，
  避免 Wine/Proton 游戏继承后影响非输入框；需要 XIM 的 XWayland 应用按应用
  设置 `XMODIFIERS=@im=miuni`（GTK3/CEF 另设 `GTK_IM_MODULE=xim`）。
- **设置前端与文档**：新增防误触开关与配置说明，三语 README 和设计文档同步更新。

## 已知限制

- 目标环境为 Wayland + niri；XWayland 应用需使用 XIM 协议，Qt5/Qt6 已移除
  XIM 前端，不在支持范围内。不支持独立 X11 会话。
- 同一时间只能运行一个 Wayland 输入法（先停止 fcitx5/ibus）；同名 XIM
  服务器也不要与其它输入法同时占用。
- ARM64（aarch64）构建为交叉编译产物，未经真机测试，文件名带 `-untested`。
- Flatpak 与 x86_64 AppImage 的入口是 `miuni-settings` 设置前端。
- 启用 Steam 自动配置会完全禁用对应游戏的 XIM，游戏内聊天框也无法使用
  Miuni；需要时删除该游戏的启动选项即可。

## 下载与安装

发布文件附在 GitHub Release 中，并提供 `SHA256SUMS` 校验：

| 格式 | x86_64 | ARM64（未经测试） |
| --- | --- | --- |
| Debian / Ubuntu | `miuni_0.1.0-beta.5_amd64.deb` | `miuni_0.1.0-beta.5_arm64-untested.deb` |
| Fedora / RPM | `miuni-0.1.0-beta.5-1.x86_64.rpm` | `miuni-0.1.0-beta.5-1.aarch64-untested.rpm` |
| Arch Linux | `miuni-0.1.0-beta.5-x86_64.pkg.tar.zst` | `miuni-0.1.0-beta.5-aarch64-untested.pkg.tar.zst` |
| Alpine | `miuni-0.1.0_beta5-x86_64.apk` | `miuni-0.1.0_beta5-aarch64-untested.apk` |
| AppImage | `Miuni-0.1.0-beta.5-x86_64.AppImage` | `Miuni-0.1.0-beta.5-aarch64-untested.AppImage` |
| Flatpak（设置前端） | `Miuni-Settings-0.1.0-beta.5-x86_64.flatpak` | 未提供 |

```sh
sha256sum -c SHA256SUMS

sudo dpkg -i miuni_0.1.0-beta.5_amd64.deb
sudo rpm -i miuni-0.1.0-beta.5-1.x86_64.rpm
sudo pacman -U miuni-0.1.0-beta.5-x86_64.pkg.tar.zst
sudo apk add --allow-untrusted miuni_0.1.0_beta5-x86_64.apk
chmod +x Miuni-0.1.0-beta.5-x86_64.AppImage && ./Miuni-0.1.0-beta.5-x86_64.AppImage
flatpak install --user Miuni-Settings-0.1.0-beta.5-x86_64.flatpak
```
