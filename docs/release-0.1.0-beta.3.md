# Miuni 0.1.0-beta.3 — Beta 发行版

本版新增三种可自定义输入模式、2+1 混合模式、候选方向键操作、长按退格连续删除、
Enter+U/V 临时模式快捷键，并同步更新设置前端与打包。

## 本版重点

- **三种自定义输入模式**：默认 `Ctrl+Space` 在模式 1 / 2 / 3 之间循环切换；
  每种模式可配置为 `1+1`（双语言混合）、`1+1+1`（三单语言槽位）、`2+1`
  （混合对 + 单语言，Shift 切换）或 `mixed`（最多三语言加权混合），语言与权重
  均可自定义（`[profiles.1]` / `[profiles.2]` / `[profiles.3]`）。
- **2+1 混合模式**：例如中英混合输入，按 Shift 切到日文。
- **候选窗口操作**：`↑` / `↓` 在当前页选词，`←` / `→` 翻页，数字键选择当前页编号；
  `candidates.page_size` 已生效（默认每页 5 条）。
- **长按退格连续删除**：组字清空后继续透传到应用连续删除。
- **U / V 模式默认快捷键**：按住 `Enter` 再按 `U` / `V` 进入 U/V 模式，兼容原有
  `ctrl+u` / `ctrl+v` 等自定义配置。
- **设置前端同步**：语言页支持编辑三个模式的类型、语言与权重，以及模式和内部
  槽位的切换按键。
- **文档**：默认 README 改为英文，并在开头链接 `README.cn.md` 与 `README.jp.md`；
  删除旧版免责声明与旧原型描述。

## 配置示例

```toml
schema_version = 6

[slots]
bindings = ["shift-tap=cycle"]
shift_tap = "forward"

[profiles]
bindings = ["ctrl+space=cycle"]

[profiles.1]
kind = "1+1+1"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]

[profiles.2]
kind = "2+1"
languages = ["zh:1.0", "en:1.2", "ja:0.8"]

[profiles.3]
kind = "mixed"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]
```

## 已知限制

- 仅支持 Wayland + niri；不支持 X11、XWayland。
- 同一时间只能运行一个输入法（先停止 fcitx5/ibus）。
- ARM64（aarch64）构建为交叉编译产物，未经真机测试，文件名带 `-untested`。
- Flatpak 与 x86_64 AppImage 的入口是 `miuni-settings` 设置前端。

## 下载与安装

发布文件附在 GitHub Release 中，并提供 `SHA256SUMS` 校验：

| 格式 | x86_64 | ARM64（未经测试） |
| --- | --- | --- |
| Debian / Ubuntu | `miuni_0.1.0-beta.3_amd64.deb` | `miuni_0.1.0-beta.3_arm64-untested.deb` |
| Fedora / RPM | `miuni-0.1.0-beta.3-1.x86_64.rpm` | `miuni-0.1.0-beta.3-1.aarch64-untested.rpm` |
| Arch Linux | `miuni-0.1.0-beta.3-x86_64.pkg.tar.zst` | `miuni-0.1.0-beta.3-aarch64-untested.pkg.tar.zst` |
| Alpine | `miuni-0.1.0_beta3-x86_64.apk` | `miuni-0.1.0_beta3-aarch64-untested.apk` |
| AppImage | `Miuni-0.1.0-beta.3-x86_64.AppImage` | `Miuni-0.1.0-beta.3-aarch64-untested.AppImage` |
| Flatpak（设置前端） | `Miuni-Settings-0.1.0-beta.3-x86_64.flatpak` | 未提供 |

```sh
sha256sum -c SHA256SUMS

sudo dpkg -i miuni_0.1.0-beta.3_amd64.deb
sudo rpm -i miuni-0.1.0-beta.3-1.x86_64.rpm
sudo pacman -U miuni-0.1.0-beta.3-x86_64.pkg.tar.zst
sudo apk add --allow-untrusted miuni-0.1.0_beta3-x86_64.apk
chmod +x Miuni-0.1.0-beta.3-x86_64.AppImage && ./Miuni-0.1.0-beta.3-x86_64.AppImage
flatpak install --user Miuni-Settings-0.1.0-beta.3-x86_64.flatpak
```
