# Miuni

[中文](README.cn.md) | [日本語](README.jp.md)

A Rust Wayland input method that does not depend on the IBus, Fcitx, or Rime runtimes.

Miuni supports Chinese, Japanese and English modules, three customizable input modes switched with `Ctrl+Space` (`1+1`, `1+1+1`, `2+1`, and weighted `mixed`), Chinese full Pinyin / Ziran double Pinyin / Wubi 98, Japanese romaji and Mozc dictionary conversion, Simplified/Traditional Chinese conversion, Japanese kyūjitai, per-language candidate fonts, candidate paging and selection with arrow keys, client-side key repeat for held Backspace, anti-mistouch key-repeat suppression for letters and digits (on by default), config/dictionary hot reload, U/V temporary modes, personal dictionaries with the candidate menu, and a GTK4/libadwaita settings frontend. It targets Wayland + niri and includes a built-in XIM server for XWayland applications (zero extra overhead on pure Wayland; disable with `--no-xwayland`).

Chinese uses the MIT base lexicon plus Wanxiang Pinyin shipped with the app, Wubi uses the installed Shuishan Wubi 98 dictionary by default, and Japanese uses the installed full Mozc dictionary. Distribution packages install these fonts and dictionaries as data files; the daemon automatically uses them as defaults after installation instead of compiling them into the binary.

## Decisions

- Target compositor: niri.
- Wayland input method protocol: `input-method-unstable-v2`.
- US keyboard layout.
- Initial languages: Chinese, Japanese, English.
- Chinese: Ziran double Pinyin, Wubi 86.
- Japanese: romaji; kana keyboard layouts are not supported.
- Mixing: joint segmentation within a single preedit.
- Dictionaries: permissive licenses preferred, with upstream, commit and license
  recorded per source; Chinese defaults to Wanxiang Pinyin (CC BY 4.0), Wubi to
  Shuishan's Wubi 98 dictionary (GPL-3.0 plus upstream notices), and Japanese to
  Mozc, with a generic importer as well.

See [`docs/design.md`](docs/design.md) for the full architecture.

## Build and Test

```sh
cargo test --workspace
cargo check --workspace
```

## Settings Frontend

A GTK4 + libadwaita graphical config/user-dictionary frontend. Wayland only, with
responsive adaptations for niri's tiling layout:

```sh
cargo run -p miuni-settings
```

- Pages: Overview, Language, Chinese, Japanese, Input Mode, Candidates & Colors, User Dictionaries, Advanced.
- The "Enable Miuni input method" graphical switch at the top of the Overview page starts/stops `miuni-daemon` immediately. Packages include the `miuni-daemon.service` systemd user unit, so enabling also persists across logins (without systemd it falls back to an XDG autostart entry).
- Packages install `miuni-settings` with its desktop entry and icon alongside the input method under `/usr/share/applications`, so it appears as "Miuni Settings" in the application menu.
- Saving writes back to `miuni/config.toml`, and the daemon hot-reloads it on the next key press.
- The design is documented in [`docs/settings-frontend.md`](docs/settings-frontend.md);
  test results, screenshots, and the self-check list are in
  [`docs/settings-frontend-verification.md`](docs/settings-frontend-verification.md).
- After editing `.blp`, run `tools/regenerate-settings-ui.sh` to sync
  `resources/ui-prebuilt` (machines without blueprint-compiler fall back to this copy).

## Running standalone

```sh
cargo run -p miuni-daemon
```

The default mode 1 is a `1+1+1` configuration (`zh`, `ja`, `en`) with Shift-tap internal slot cycling; `Ctrl+Space` switches among the three modes. Chinese defaults to full Pinyin; Japanese defaults to Hepburn romanization.

Debug options:

```sh
# Print keys, keysyms, candidate popup and commit diagnostics
cargo run -p miuni-daemon -- --verbose

# Inject a sample composition on activation (zh=nihao, ja=kani, en=hel)
cargo run -p miuni-daemon -- --demo

# Disable XIM (XWayland application support), or choose the XIM server name
cargo run -p miuni-daemon -- --no-xwayland
cargo run -p miuni-daemon -- --xim-name miuni
# Optional: disable XIM completely in Steam game launch options (off by default)
cargo run -p miuni-daemon -- --steam-auto-config
```

Then move focus to any input field that supports `text-input-v3`:

- Letters: compose and show candidates.
- `Space`: commit the current candidate; unknown input is committed verbatim.
- `↑` / `↓`: move the selection within the current page of candidates.
- `←` / `→`: turn to the previous/next page (`candidates.page_size`, default 5).
- `Tab`: cycle through candidates.
- `1`–`9`: select the corresponding candidate on the current page and commit it.
- `Enter`: commit the raw input.
- `Esc`: cancel the current composition.
- `Backspace`: delete raw characters; holding it repeats deletion, and when the buffer is empty it passes through so the application keeps deleting.
- `Ctrl` / `Alt` / `Super` combinations: passed through.
- Password/sensitive fields: composition, candidates, and learning are disabled; key presses are passed through only.

> **Run only one input method.** If fcitx5/ibus is also auto-started, niri tells Miuni
> `input method unavailable` and Miuni exits, which looks like "the keyboard does not
> work at all". Stop it first, e.g. `pkill -x fcitx5`. Miuni does not hard-code a
> 108-key US layout: it reads the XKB keymap niri sends, and logs
> `keymap ready: layouts [English (US)]` so the active layout is visible.

### XWayland / XIM applications

Miuni includes a built-in XIM server for XWayland applications, with no fcitx/ibus daemon required. When `DISPLAY` is present the daemon registers `@server=miuni` on X11; on a pure Wayland session (no `DISPLAY`) it never opens an X11 connection and adds no overhead. The X11 socket is folded into the daemon's existing `poll()` loop with no extra threads or polling timers, and the XIM candidate window is created lazily, so the Wayland input path gains no per-key cost.

Point X11 clients at Miuni through XIM, but set `XMODIFIERS=@im=miuni` and `GTK_IM_MODULE=xim` **only for the XWayland applications that need XIM**. Do not export them session-wide (niri's `environment` block or `environment.d`): Wine/Proton and other X11 games inherit `XMODIFIERS` and keep one focused input context for the whole game window, so every key press would be sent to the IME and pop up candidates outside text fields. `GTK_IM_MODULE=xim` must also stay per-application because globally it makes native GTK3 Wayland apps load the XIM module and lose `text-input-v3`:

```sh
# Only XWayland GTK3/CEF apps, for example Steam
XMODIFIERS=@im=miuni GTK_IM_MODULE=xim steam
```

- XIM-capable clients work directly, such as GTK3, Xlib programs and Electron/Chromium; Qt5/Qt6 removed their XIM frontend and are not covered.
- On the XIM path each focused IC starts in **passthrough**: ordinary keys, modifiers and game shortcuts reach the application unchanged, with no composition or candidate popup. Composition turns on automatically when the client reports a real text-caret anchor (spot/area via `SetIcValues`) or selects a Position/Area input style. Wine/Proton-style clients that keep one IC for the whole window and never report a caret can toggle composition for the focused IC with **Super+Space** (the chord is fully swallowed and never leaks a lone Super press); focus changes and resets return to passthrough. Native Wayland input is unaffected.
- Native Wayland applications (such as Qt6 WeChat and native GTK3/CEF games) use `text-input-v3` and need none of these variables.
- XWayland GTK/CEF apps such as Steam can set the two variables in their desktop entry or launch wrapper. Because XIM now starts in passthrough mode, games launched by Steam no longer need bulk launch-option overrides to stay quiet. You can still opt in with `--steam-auto-config` or `MIUNI_STEAM_AUTO_CONFIG=1`: it scans Steam libraries and `localconfig.vdf`, idempotently appending `XMODIFIERS=@im=none %command%` for installed and future games while preserving other launch options and other `XMODIFIERS=` overrides, never editing while Steam is running, respecting manual deletion, and recording state in `~/.local/state/miuni/steam-auto-config.state`; `--no-steam-auto-config` / `MIUNI_NO_STEAM_AUTO_CONFIG=1` forces it off. Opting in completely disables XIM for those games, including in-game chat; remove that game's option to use Miuni there.
- The XIM candidate window is an override-redirect XWayland window that reuses the candidate theme and Chinese/Japanese fonts, also draws the preedit for Position/Nothing styles, and supports click selection, the context menu and scrolling.
- If the X11 connection drops (for example when XWayland restarts), Miuni reconnects with backoff; if another input method already owns the same XIM name, Miuni does not steal it.
- `--xim-name NAME` or `MIUNI_XIM_NAME` changes the server name (the client's `XMODIFIERS=@im=NAME` must match); `--no-xwayland` or `MIUNI_NO_XWAYLAND=1` disables XIM completely.

The candidate window uses niri's native input-method popup and does not depend on GTK/Qt. Candidates pick a font per language: Chinese uses the **MiSans Medium installed with the app** (`candidates.font`) and Japanese uses the **installed Noto Sans CJK JP** (`candidates.japanese_font`), so the same Unicode character is never confused when the Chinese and Japanese glyph standards differ. Characters missing from MiSans/Noto fall back per glyph to the installed **Lorchin Sans (落尘无衬) P0/P2** fonts instead of rendering blank. Fonts are installed as package data files under `/usr/share/fonts/miuni/`, not compiled into the daemon binary; empty config values automatically select these defaults. They can still be overridden with `--font PATH` / `--ja-font PATH`, `MIUNI_FONT_DIR` or config keys. Only when no usable font can be found does it fall back to the ASCII bitmap font.

Dictionaries are likewise installed as data files under `/usr/share/miuni/dicts/` (source checkouts use `data/`). When `zh.pinyin.dictionary`, `zh.wubi.table` or `ja.dictionary` is empty, the installed default dictionaries are loaded automatically without setting any paths; `MIUNI_DATA_DIR` can point to another data directory.

## Input Modes

Miuni provides three customizable input modes. Press **Ctrl+Space** to cycle mode 1 -> 2 -> 3. Each mode is configured under `[profiles.1]`, `[profiles.2]`, `[profiles.3]` in `config.toml`, or in the Settings frontend:

| Kind | Behavior |
| --- | --- |
| `1+1` | Two languages mixed in one composition; requires exactly 2 distinct languages. |
| `1+1+1` | Three independent single-language slots; internal `slots.bindings` switches slots (Shift tap by default). Languages may repeat. |
| `2+1` | First two languages mixed together, third single; internal `slots.bindings` switches pair <-> single (Shift tap by default). |
| `mixed` | Up to 3 weighted languages mixed in one composition. |

Default configuration:

```toml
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
languages = ["zh:1.0", "en:1.2", "ja:0.8"]   # Chinese + English mixed, Shift -> Japanese

[profiles.3]
kind = "mixed"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]
```

- `languages` entries use `language[:weight]`; weights apply to `mixed`, `1+1`, and the pair of `2+1`.
- Switching modes or internal slots commits the currently selected candidate (or raw input) first, then clears the composition buffer.
- `1+1` and `mixed` modes have no internal slots, so `slots.bindings` is ignored in those modes.
- `profiles.bindings` defaults to `ctrl+space=cycle`; `slots.bindings` defaults to `shift-tap=cycle`.
- Triggers use `shift-tap`, `ctrl+space`, `alt+1`, etc. with exact modifier matching; actions are `cycle`, `toggle:N,M`, and `activate:N`.
- Shift-tap protocol handling is configurable with `slots.shift_tap = "forward"` (instant, zero delay) or `"swallow"` (a lone tap is completely hidden, with a small chord delay).
- CLI flags configure mode 1: `--assembly 1+1|1+1+1|2+1|mixed`, `--slots zh,en,ja`, `--mixed zh:1.0,en:1.2`, `--mode-binding ...`, and `--slot-binding ...`.

## Chinese

```sh
# 全拼（默认）
cargo run -p miuni-daemon -- --zh-scheme pinyin

# 自然码双拼
cargo run -p miuni-daemon -- --zh-scheme pinyin --double-pinyin
cargo run -p miuni-daemon -- --zh-scheme pinyin --shuangpin ziranma

# 五笔 98（默认使用随应用安装的水杉 98 五笔词库）
cargo run -p miuni-daemon -- --zh-scheme wubi

# 拼音和五笔同时参与同一段组字
cargo run -p miuni-daemon -- --zh-scheme pinyin+wubi

# 使用自定义五笔码表替换默认词库
cargo run -p miuni-daemon -- --zh-scheme wubi \
  --wubi-table data/local/my-wubi.tsv

# 候选输出繁体中文
cargo run -p miuni-daemon -- --traditional
```

- The installed MIT base lexicon has 72,994 lines (single-character readings and 20,000
  high-frequency words); it is merged with about 1.73 million lines of the Wanxiang
  Pinyin core lexicon, covering all CJK Unified Ideograph blocks of Unicode 18.0.
- `--traditional` (config `zh.traditional = true`) converts Chinese candidates to Traditional Chinese.
  Words in the lexicon are converted whole (`头发` → `頭髮`, `干净` → `乾淨`); anything not
  in the lexicon falls back to a per-character table. The OpenCC tables are bundled with the project, so there is no runtime OpenCC dependency.
- Chinese uses the installed **Wanxiang Pinyin** core lexicon by default (CC BY 4.0,
  attributed to amzxyz; see [`data/README.md`](data/README.md) for source and
  conversion). To update or extend it, import with `miuni-dict import -l zh` and set
  `zh.pinyin.dictionary`; it is merged on top of the default lexicon.
- Double Pinyin currently implements only Ziranma; `DoublePinyinScheme` is a standalone interface —
  adding Xiaohe/Microsoft/Sogou only needs a new scheme implementation and a registration entry; the lexicon stays full-Pinyin, so the two do not interfere.
- Wubi currently implements the 98 version; by default it uses the
  installed **Shuishan Wubi 98 dictionary** (GPL-3.0 plus upstream notices; see
  [`data/README.md`](data/README.md)). `WubiVersion` is likewise a standalone interface,
  so other versions only need a version implementation and a code table.
- A non-empty `zh.wubi.table` replaces the default Wubi dictionary; custom tables use
  `code<TAB>surface<TAB>weight`.

## Japanese

```sh
# 平文式（默认）
cargo run -p miuni-daemon -- --slots ja,ja,ja

# 训令式 / 日本式
cargo run -p miuni-daemon -- --slots ja,ja,ja --romaji kunrei
cargo run -p miuni-daemon -- --slots ja,ja,ja --romaji nihon

# 汉字候选输出旧字体（kyūjitai）
cargo run -p miuni-daemon -- --slots ja,ja,ja --kyujitai
```

- The input table accepts Hepburn, Kunrei-shiki, and Nihon-shiki spellings alike: `shi/si`,
  `chi/ti`, `tsu/tu`, `fu/hu`, and `ja/zya` all work, so switching standards never breaks your muscle memory.
- `--kyujitai` (config `ja.kyujitai = true`) converts Japanese kanji candidates to old-style forms:
  `広島` → `廣島`, `学校` → `學校`. Kana, long vowel marks, and punctuation stay unchanged.
- Lowercase output produces hiragana: `kani` → `かに`.
- Holding Shift or enabling Caps Lock outputs full-width katakana: `KANI` → `カニ`. XKB reports
  an uppercase keysym in both cases, so no extra protocol state is needed.
- `--no-katakana-shift` turns off katakana mode.
- Japanese uses the installed full **Mozc** OSS dictionary by default (BSD-3-Clause plus
  IPAdic and other notices), so kana → kanji conversion works out of the box.
  A non-empty `ja.dictionary` replaces it with your own import.
- Conversion is still segment/word based; whole-sentence kana → kanji conversion is not
  implemented yet.

## Dictionary Import

Chinese and Japanese dictionaries are installed with the package and used as defaults, so a normal install needs no import or manual paths. `miuni-dict` is for updating, replacing or importing your own data; the default format is chosen per language:

```sh
# Chinese: Rime-style YAML (optional, merged on top of the default lexicon)
cargo run -p miuni-dict-cli -- import -l zh \
  -i zi.dict.yaml -o data/local/zh-wanxiang.tsv

# Japanese: Mozc (optional, replaces the default Mozc lexicon)
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary00.txt -o data/local/ja-mozc.tsv

# Mozc dictionary00..09 can be passed as a directory
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary_oss/ -o data/local/ja-mozc.tsv
```

- `-l zh` defaults to the `rime` format plus a CJK Unified Ideograph filter.
- `-l ja` defaults to the `mozc` format plus a kanji/kana filter.
- `--format generic-tsv` and `--filter none` are also supported.
- The import result is Miuni's TSV: `code<TAB>surface<TAB>weight`.
- The importer itself downloads nothing; the default data's upstream, commit and
  licenses are recorded in [`data/README.md`](data/README.md).

Override the default dictionaries in the config file:

```toml
[zh.pinyin]
# merged on top of the installed MIT + Wanxiang Pinyin lexicon
dictionary = "data/local/zh-wanxiang.tsv"

[zh.wubi]
version = "98"
# empty = installed Shuishan Wubi 98 dictionary; non-empty replaces it
table = "data/local/my-wubi.tsv"

[ja]
# non-empty replaces the default Mozc lexicon; empty = installed full Mozc
dictionary = "data/local/ja-mozc.tsv"
```

With the default Mozc lexicon, lowercase romaji is first converted to kana and then looked up: `kani` → `蟹` (`かに` is still kept among the candidates);
holding Shift/Caps Lock still forces katakana output and skips the kanji lookup.

## User Dictionaries

You can create multiple named user dictionaries, import into them separately, and they never overwrite each other:

```sh
# 创建
cargo run -p miuni-dict-cli -- user create 工作

# 导入已有 TSV（多个 --input 可合并）
cargo run -p miuni-dict-cli -- user import 工作 -i my-words.tsv -l zh
# Rime-style YAML / Mozc can also be imported
cargo run -p miuni-dict-cli -- user import 工作 -i zi.dict.yaml -l zh -f rime

# 单条添加
cargo run -p miuni-dict-cli -- user add 工作 nihao 你好

# 查看 / 删除 / 改名 / 删除整个词库
cargo run -p miuni-dict-cli -- user list
cargo run -p miuni-dict-cli -- user delete 工作 你好
cargo run -p miuni-dict-cli -- user rename 工作 新名字
cargo run -p miuni-dict-cli -- user remove 工作
```

Each dictionary is a standalone directory:

```text
~/.local/share/miuni/dicts/工作/
  meta.toml   # name / language / priority / enabled
  dict.tsv    # code<TAB>surface<TAB>weight
```

Configuration:

```toml
[user_dict]
enabled = true
dir = ""              # 留空 = $XDG_DATA_HOME/miuni/dicts
default = "personal"  # 右键操作写入这个词库
```

Candidate list operations:

- **Right-clicking a candidate** opens a menu: `删除「词」`, `置顶「词」`.
- Left-clicking a candidate commits it directly.
- **Scroll the mouse wheel over the candidate window** to move the highlight row
  by row; the horizontal wheel never changes the selection. While the pointer
  is over the popup the wheel does not reach the application underneath.
  Wayland does not let a client capture the pointer globally, so once the
  pointer leaves the popup the wheel belongs to the application again.
- If your environment does not deliver pointer events to the input method's candidate window, press `Menu` or `Shift+F10` to open the same menu.
- **Words already in the system dictionary are neither deleted nor pinned**; a message notes that they "belong to the system dictionary".
- Deletion only affects user dictionaries; pinning writes the current raw code and candidate word to `user_dict.default` and gives it the highest weight.
- User dictionaries hot-reload automatically; after editing or deleting a file, the change takes effect on the next key press/activation.

## 2+1, 1+1, and Mixed Details

- **`1+1`**: both languages are decoded together inside one preedit. Example: `kind = "1+1"`, `languages = ["zh:1.0", "en:1.2"]`.
- **`1+1+1`**: the three languages are independent single-language slots; `Shift` (or a custom `slots.bindings`) cycles them without mixing.
- **`2+1`**: the first two languages are decoded together (for example Chinese + English), and the third is the alternate single language; `Shift` switches between the mixed pair and the single language. Logical internal slot `0` is the pair and `1` is the single language.
- **`mixed`**: up to 3 distinct weighted languages compete inside the same preedit. `composition.language_weight` controls overall weight strength and `composition.switch_penalty` controls the cost of switching languages within a segment.

All languages and weights are customizable per mode; `Ctrl+Space` cycles modes 1, 2, 3 (configurable via `profiles.bindings`).

## Hot Reload

Enabled by default. After you edit the config file, the Pinyin/Wubi/Japanese dictionaries, or the fonts, everything is **reloaded automatically on the next key press or when the input field is reactivated**, with no restart needed:

- Watches: the config file, `zh.pinyin.dictionary`, `zh.wubi.table`, `ja.dictionary`, `candidates.font`, `candidates.japanese_font`.
- Command-line arguments are re-applied after a reload, so startup options like `--mixed` are not accidentally overridden by the config file.
- On reload, the current candidate is committed first and then the coordinator is rebuilt, so no characters are lost.
- Disable with `--no-reload` or the config key `reload.enabled = false`.
- It is fine if the config file does not exist at startup; it will be hot-loaded once it appears.

## U / V Modes

Two temporary modes, entered with a key combo by default; the trigger can be changed to another combo or to a standalone key:

```toml
[modes.u]
enabled = true
trigger = "enter+u"   # also ctrl+u, alt+u, or a bare u
cjk_only = true

[modes.v]
enabled = true
trigger = "enter+v"   # also ctrl+v, alt+v, or a bare v
symbols = true
```

- **U mode**: enter a Unicode code point. Hold `Enter`, press `U`, then type `4e00` and the candidate is `一`; Space/Enter commits, Esc exits, Backspace deletes.
  - With `cjk_only = true` only CJK Unified Ideographs are accepted; set it to false to enter any Unicode character.
  - The `u+4e00` spelling is also accepted.
- **V mode**: number/date/time/symbol conversion.
  - `123` → `一百二十三` / `壹佰贰拾叁`
  - `123.45` → `一百二十三点四五`
  - `2026-12-13` → `二〇二六年十二月十三日`
  - `12:30` → `十二点三十分`
  - A single digit `1`–`9` → symbol groups (`v1` punctuation, `v3` math symbols, etc.)
  - Space/Enter commits, Tab cycles candidates, Esc exits.
- A standalone-key trigger (e.g. `trigger = "u"`) only takes effect when the composition buffer is empty, so it does not interrupt Pinyin/English input; the trade-off is that you cannot type that letter directly at the start of a segment.
- The default `enter+u` / `enter+v` chords are swallowed while the input method is active (hold Enter and press U/V; Enter is not committed); you can also use `ctrl+u` / `ctrl+v`, `alt+u` / `alt+v`, or a standalone key.
- Changing the trigger takes effect via hot reload.

## niri Protocol Probe

```sh
# 查看当前 Wayland 会话暴露的全局接口
cargo run -p miuni-probe -- --list

# 启动输入法探针，然后焦点移到任意支持 text-input-v3 的输入框
cargo run -p miuni-probe
```

The probe will:

1. Bind `zwp_input_method_manager_v2`.
2. Create the input method and a virtual keyboard.
3. Request a keyboard grab while text input is active.
4. Forward physical keys and modifiers verbatim, verifying the anti-loop path.
5. Print state such as surrounding text, content type, and serial.

`--once` exits after receiving the first complete activation frame.

## CJK Unified Ideograph Criteria

All East Asian script modules share `miuni-cjk`, which recognizes only the **CJK Unified Ideograph**
blocks of Unicode 18.0 (`Blocks-18.0.0.txt`):

- The BMP block `U+4E00–9FFF` plus Extensions A–J (including `2EBF0–2EE5F` and `323B0–3347F`).
- Compatibility Ideographs (`F900–FAFF`, `2F800–2FA1F`) are excluded: they are presentation variants of unified characters.
- Every character is validated during dictionary import; anything that is not a unified ideograph is discarded.

So Chinese, Japanese kanji, Korean hanja, Vietnamese Chữ Nôm, and Square Zhuang all go through the same
range table, and adding a language requires no change to character classification. The Pinyin lexicon already covers all 11 blocks.

## Language Prior Baseline

```sh
cargo run --release -p miuni-langid-eval
```

The evaluator will:

1. Train one scorer per language in the language pool (currently `zh, ja, en, ko`).
2. Compare three tiers of evidence: plain n-grams, plus the syllable table, plus the dictionary.
3. Enumerate three-way and two-way choices from the pool, freely assembling them from the same set of scorers.
4. Output per-key latency and verify the flattening equivalence of `2+1` and `1+1+1`.

The syllable table and dictionary are **segment-level** evidence, attached to each language's scorer and
effective along lattice edges; the byte-level prior only supplies language probability. With all three combined, the three-way macro average rises from 82.18% to 87.72%.

Assembly is a weighted composition tree: `1`, `1+1`, `2+1`, and `1+1+1` are the same structure;
combinations are not enumerated. Adding a language only needs data and one scorer.

See [`docs/langid-backend.md`](docs/langid-backend.md) for results. The prior is not yet enabled in the daemon by default.

## Configuration Options

All configurable options live in `miuni-config`, the single source of truth for the config file and the settings UI:

```sh
# 打印全部可设置项（JSON，供前端生成表单）
cargo run -q -p miuni-config --bin miuni-config-schema -- json

# 打印可读的选项表（docs/config.md 就是它生成的）
cargo run -q -p miuni-config --bin miuni-config-schema -- markdown

# 打印当前生效配置
cargo run -q -p miuni-daemon -- --print-config
```

Every option carries: dotted path, type, range, default value, description, whether it is already in effect, and whether a restart is required.
See [`docs/config.md`](docs/config.md) for the option table.

### Config File

By default it reads `$MIUNI_CONFIG`, otherwise `$XDG_CONFIG_HOME/miuni/config.toml`, otherwise
`~/.config/miuni/config.toml`. See [`config.example.toml`](config.example.toml) for a complete example:

```sh
# 指定文件
cargo run -p miuni-daemon -- --config ~/.config/miuni/config.toml

# 忽略配置文件，只用默认值
cargo run -p miuni-daemon -- --no-config
```

Precedence is **built-in defaults < config file < command line**. Example:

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

[modes.u]
enabled = true
trigger = "enter+u"
cjk_only = true

[modes.v]
enabled = true
trigger = "enter+v"
symbols = true

[reload]
enabled = true

[zh]
schemes = ["pinyin"]
traditional = true

[zh.pinyin]
double_pinyin = true
double_pinyin_scheme = "ziranma"
dictionary = "data/local/zh-wanxiang.tsv"

[ja]
katakana_on_shift = true
kyujitai = true
dictionary = "data/local/ja-mozc.tsv"

[ja.romaji]
standard = "hepburn"

[user_dict]
enabled = true
dir = ""
default = "personal"

[candidates]
font = ""
japanese_font = ""

[popup]
theme = "auto"
corner_radius = 16
background = "0x00000000"
selected = "0x00000000"
```

The candidate popup is drawn in Material 3: light/dark palettes, a rounded panel,
and a tonal pill for the selected row. The light theme's accent is `#66CCFF`,
with the remaining surface colours tuned to match. The popup renders at the
display's scale (including fractional 1.25/1.5x): a higher-resolution buffer is
presented with `set_buffer_scale`, so text stays sharp. `theme = "auto"` follows
the desktop (GTK settings, the GNOME `color-scheme` key, or the freedesktop
portal; `MIUNI_POPUP_THEME=light|dark` overrides it). Leaving a colour at
`0x00000000` uses the theme colour.

Unknown keys, unknown sections, type errors, and unknown enum values make startup fail; path fields support `~/`.

The same keys can also override things at runtime, for example:

```sh
cargo run -p miuni-daemon -- --slots zh,ja,en --shift-tap swallow
```

## workspace

```text
crates/miuni-core       共享类型
crates/miuni-module    输入方案模块接口、格边、LanguagePrior
crates/miuni-lattice   多语言 top-K 格解码
crates/miuni-cjk       CJK 统一表意文字区段（Unicode 18.0）
crates/miuni-data      Locate installed dictionaries and fonts at runtime
crates/miuni-dict      TSV 码表/词库、前缀查询、CJK 过滤
crates/miuni-english   英文补全模块
crates/miuni-pinyin    中文全拼与双拼（自然码）
crates/miuni-wubi      中文五笔引擎（98 版）
crates/miuni-romaji    日文罗马字 → 假名/片假名
crates/miuni-variant   汉字变体：简体 ↔ 繁体、日文旧字体
crates/miuni-engine    组字协调器
crates/miuni-langid    CPU n-gram 语言先验与合成数据
crates/miuni-config    可配置项的单一来源、校验与 schema 导出
crates/miuni-ui        候选 popup 渲染（ASCII 位图 + 中/日分字体 CJK）
crates/miuni-protocol  直接 Wayland 协议绑定
crates/miuni-xim       Built-in XIM server and XWayland candidate window
apps/miuni-probe       niri/Wayland 协议探针
apps/miuni-daemon      standalone 输入法
apps/miuni-dict        词典导入 CLI（Rime 风格 YAML / Mozc / 通用 TSV）
apps/miuni-keytest     低层 virtual-keyboard 测试工具
apps/miuni-langid-eval 语言先验准确率与延迟评估
data/                  可再分发的词典数据与许可证
tools/                 码表导入脚本
```

The protocol XML comes from wlroots and is used solely as the protocol specification; its source
and license are documented in [`protocols/README.md`](protocols/README.md).
