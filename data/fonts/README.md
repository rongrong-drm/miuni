# 内置候选字体

这两个字体通过 `include_bytes!` 编译进 `miuni-ui`，守护进程启动时直接使用，
不再依赖系统字体查找。只有显式配置 `candidates.font` / `candidates.japanese_font`
或设置 `MIUNI_FONT` / `MIUNI_JA_FONT` 时才会覆盖内置字体。

| 文件 | 用途 | 版权 / 许可证 |
| --- | --- | --- |
| `MiSans-Medium.ttf` | 中文（以及其他文字兜底） | © Xiaomi Inc.，MiSans 字体知识产权许可协议，见 `../licenses/MiSans-LICENSE.txt` |
| `NotoSansCJKjp-Regular.otf` | 日文（Noto Sans CJK JP 单字面） | © Google/Adobe，SIL Open Font License 1.1，见 `../licenses/NotoSansCJK-OFL.txt` |

注意：

- 字体文件未做修改。MiSans 许可要求在软件中注明使用了 MiSans；关于窗口和
  `data/README.md` 已注明。
- 如果单独重新分发这些字体文件，请先确认上游许可证；本项目的 MIT/Apache
  许可证不覆盖字体本身。
- 字体体积较大（约 27MB），会随守护进程二进制一起分发。
