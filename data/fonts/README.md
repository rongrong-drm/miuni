# 随应用安装的候选字体

这些字体随发行包安装为数据文件（通常位于 `/usr/share/fonts/miuni/`），不会通过
`include_bytes!` 编译进二进制。守护进程启动时直接读取这些文件，源码运行时使用仓库的
`data/fonts/`。只有显式配置 `candidates.font` / `candidates.japanese_font` 或设置
`MIUNI_FONT` / `MIUNI_JA_FONT` 时才会覆盖默认主字体；`MIUNI_FONT_DIR` 可指定其他字体目录。

| 文件 | 用途 | 版权 / 许可证 |
| --- | --- | --- |
| `MiSans-Medium.ttf` | 中文主字体（以及其他文字兜底） | © Xiaomi Inc.，MiSans 字体知识产权许可协议，见 `../licenses/MiSans-LICENSE.txt` |
| `LorchinSansP0_merge_glyphs.ttf` | 落尘无衬 P0：主字体缺字时回退（基本区、扩展 A/G/H/J、兼容汉字等） | © Losketch，WTFPL，见 `../licenses/LorchinSans-WTFPL.txt` |
| `LorchinSansP2_merge_glyphs.ttf` | 落尘无衬 P2：主字体缺字时回退（扩展 B/C/D/E/F/I、兼容补充等） | © Losketch，WTFPL，见 `../licenses/LorchinSans-WTFPL.txt` |
| `NotoSansCJKjp-Regular.otf` | 日文主字体（Noto Sans CJK JP 单字面） | © Google/Adobe，SIL Open Font License 1.1，见 `../licenses/NotoSansCJK-OFL.txt` |

落尘无衬（Lorchin Sans）来自 <https://github.com/Losketch/LorchinSans> 的
`V2.500`（commit `3d833e682074fe5644cb77ff0b3225ead467f710`），使用合并轮廓
版本（`*_merge_glyphs.ttf`），文件未修改。MiSans 没有的汉字（例如基本区尾部
新收录字和扩展 B–J 的罕见字）会逐字回退到落尘无衬 P0/P2，不再显示为空白。

注意：

- 字体文件未做修改。MiSans 许可要求在软件中注明使用了 MiSans；关于窗口和
  `data/README.md` 已注明。
- 如果单独重新分发这些字体文件，请先确认上游许可证；本项目的 MIT/Apache
  许可证不覆盖字体本身。
- 字体体积较大（约 58MB），会随安装包一起安装到字体目录。
