# Miuni

[English](README.md) | [中文](README.cn.md)

IBus・Fcitx・Rime のランタイムに依存しない、Rust 製の Wayland 入力法プロジェクト。

中国語・日本語・英語モジュール、`Ctrl+Space` で切り替える 3 つのカスタマイズ可能な入力モード（`1+1`・`1+1+1`・`2+1`・重み付き `mixed`）、中国語の全ピイン／自然码ツーピン／五筆 98、日本語ローマ字と Mozc 辞書変換、中国語の簡体字⇄繁体字変換、日本語旧字体、言語別候補フォント、方向キーによる候補のページ送り・選択、Backspace 長押しの連続削除、誤タッチ防止（既定で有効、数字・英字キーの長押しでは連続入力しない）、設定・辞書のホットリロード、U/V 一時モード、個人辞書と候補メニュー、GTK4/libadwaita 設定フロントエンドに対応する。対象は Wayland + niri で、XWayland アプリ向けに組み込み XIM サーバーを備える（純粋な Wayland では追加オーバーヘッドなし、`--no-xwayland` で無効化可能）。

中国語は MIT 基礎辞書と万象ピイン辞書、五筆はデフォルトで水杉入力法の 98 五筆辞書、日本語は Mozc 全量辞書をアプリと一緒に配布する。ディストリビューションのパッケージはフォントと辞書をデータファイルとしてシステムにインストールし、デーモンはインストール直後からそれらを既定のデータとして自動使用する（バイナリへコンパイルしない）。

## 確定済みの方針

- ターゲットコンポジタ：niri。
- Wayland 入力法プロトコル：`input-method-unstable-v2`。
- US キーボード。
- 初期言語：中国語、日本語、英語。
- 中国語：自然码ツーピン、五筆 86。
- 日本語：ローマ字。かなキーボードレイアウトは対応しない。
- 混合方式：同じ preedit の一区内で統合的に分かち書きを行う。
- 辞書：寛容なライセンスを優先し、上流・コミット・ライセンスを個別に記録する。
  中国語は万象ピイン（CC BY 4.0）、五筆は水杉入力法の 98 辞書（GPL-3.0 と上流の通知）、
  日本語は Mozc をデフォルトとし、汎用のインポータも提供する。

完全なアーキテクチャは [`docs/design.md`](docs/design.md) を参照。

## ビルドとテスト

```sh
cargo test --workspace
cargo check --workspace
```

## 設定フロントエンド

GTK4 + libadwaita 製の GUI 設定・辞書フロントエンド。Wayland のみに対応し、niri の
タイルレイアウトに合わせたレスポンシブ対応をしている：

```sh
cargo run -p miuni-settings
```

- ページ：概要、言語、中国語、日本語、入力モード、候補と配色、個人辞書、詳細。
- 概要ページ上部の「Miuni 入力メソッドを有効にする」グラフィカルスイッチは `miuni-daemon` を即時に起動・停止する。パッケージには systemd ユーザーユニット `miuni-daemon.service` が含まれるため、有効化は次回以降のログインにも永続化される（systemd が無い場合は XDG 自動起動エントリへフォールバック）。
- パッケージは `miuni-settings` をデスクトップエントリとアイコンとともに `/usr/share/applications` へインストールし、アプリケーションメニューに「Miuni 設定」として表示される。
- 設定の保存は `miuni/config.toml` に書き戻され、デーモンは次のキー押下時にホットリロードする。
- 設計は [`docs/settings-frontend.md`](docs/settings-frontend.md) を参照。
  実測・スクリーンショット・セルフチェックリストは
  [`docs/settings-frontend-verification.md`](docs/settings-frontend-verification.md) を参照。
- `.blp` を変更したら `tools/regenerate-settings-ui.sh` を実行して
  `resources/ui-prebuilt` を同期する（blueprint-compiler が無いマシンはこの同梱版をフォールバックとして使う）。

## スタンドアロンの実行

```sh
cargo run -p miuni-daemon
```

デフォルトのモード 1 は `1+1+1`（`zh`・`ja`・`en`、Shift シングルタップで内部スロットをローテーション）。`Ctrl+Space` でモード 1/2/3 を順に切り替える。中国語はデフォルトで全ピイン、日本語はデフォルトでヘボン式ローマ字である。

デバッグオプション：

```sh
# 打印按键、keysym、候选 popup 和提交信息
cargo run -p miuni-daemon -- --verbose

# 激活时按当前槽位注入示例组字（zh=nihao, ja=kani, en=hel）
cargo run -p miuni-daemon -- --demo

# XIM（XWayland アプリ対応）を無効化、または XIM サーバー名を指定
cargo run -p miuni-daemon -- --no-xwayland
cargo run -p miuni-daemon -- --xim-name miuni
# 任意：Steam ゲームの起動オプションで XIM を完全に無効化（既定はオフ）
cargo run -p miuni-daemon -- --steam-auto-config
```

次に、`text-input-v3` をサポートする任意の入力欄へフォーカスを移す：

- アルファベット：組み立てて候補を表示する。
- `Space`：現在の候補をコミットする。未知の入力は原文のままコミットする。
- `↑` / `↓`：現在のページ内で候補の選択位置を移動する。
- `←` / `→`：前／次の候補ページへ移動する（1 ページの数は `candidates.page_size`、既定 5）。
- `Tab`：候補を切り替える。
- `1`–`9`：現在のページの対応する候補を選択してコミットする。
- `Enter`：元の入力をそのままコミットする。
- `Esc`：現在の組み立てを取り消す。
- `Backspace`：元の文字を削除する。長押しで連続削除し、バッファが空のときはそのまま透過してアプリ側でも連続削除する。
- `Ctrl` / `Alt` / `Super` を含む組合せキー：透過する。
- パスワード／機密フィールド：組み立て・候補・学習を無効にし、キーを透過するだけにする。

> **入力メソッドは 1 つだけ動かす。** fcitx5/ibus も自動起動していると、niri は Miuni に
> `input method unavailable` を送り、Miuni は終了する。これは「キーボードが全く
> 入力できない」ように見える。起動前に停止すること（例：`pkill -x fcitx5`）。
> Miuni は 108 キー US 配列をコードに固定せず、niri が送る XKB keymap を読む。
> 起動ログの `keymap ready: layouts [English (US)]` で現在の配列を確認できる。

### XWayland / XIM アプリ

Miuni は XIM プロトコルによる XWayland 対応を内蔵しており、fcitx/ibus デーモンは不要である。デーモンは `DISPLAY` を検出すると X11 に `@server=miuni` を登録し、純粋な Wayland セッション（`DISPLAY` 未設定）では X11 接続を作成せず追加オーバーヘッドはない。X11 ソケットは既存の主ループ `poll()` にそのまま組み込まれ、追加スレッドやポーリングタイマーはなく、XIM 候補ウィンドウも必要時にのみ生成するため Wayland 入力経路のキーごとのコストは増えない。

X11 アプリは XIM 経由で Miuni に接続するが、`XMODIFIERS=@im=miuni` と `GTK_IM_MODULE=xim` は **XIM が必要な XWayland アプリごとにだけ設定する**。セッション全体（niri の `environment` ブロックや `environment.d`）へエクスポートしてはいけない。Wine/Proton などの X11 ゲームは `XMODIFIERS` を継承し、ゲームウィンドウ全体で 1 つの入力コンテキストにフォーカスを置くため、どのキー入力も入力メソッドへ送られ、テキスト欄以外でも候補ウィンドウが開いてしまう。`GTK_IM_MODULE=xim` もグローバルに設定すると、ネイティブ GTK3 Wayland アプリが XIM モジュールを読み込み `text-input-v3` を使えなくなる：

```sh
# XWayland の GTK3/CEF アプリ専用（例：Steam）
XMODIFIERS=@im=miuni GTK_IM_MODULE=xim steam
```

- GTK3、Xlib アプリ、Electron/Chromium など XIM 対応クライアントを利用できる。Qt5/Qt6 は XIM フロントエンドが削除されているため対象外。
- XIM 経路ではフォーカス中の IC ごとに既定で**パススルー**となり、通常キー・修飾キー・ゲームのショートカットは変更されずアプリへ渡り、組字も候補ウィンドウも出ない。クライアントが実際のテキストカーソル位置（`SetIcValues` の spot/area）を通知した場合、または Position/Area 入力スタイルを使う場合は自動で組字を有効化する。Wine/Proton のようにウィンドウ全体で 1 つの IC を共有しカーソルを通知しないアプリでは、**Super+Space** でフォーカス中の IC の入力を手動で切り替えられる（このキー組み合わせは完全に消費され、単独の Super 入力は漏れない）。フォーカス移動や reset でパススルーへ戻る。ネイティブ Wayland 入力には影響しない。
- ネイティブ Wayland アプリ（Qt6 の WeChat、ネイティブ GTK3/CEF ゲームなど）は `text-input-v3` を使うため、これらの変数は不要。
- Steam などの XWayland GTK/CEF アプリではデスクトップエントリや起動ラッパーで 2 つの変数を個別に設定する。XIM が既定でパススルーになったため、Steam から起動したゲームは `XMODIFIERS` を継承しても非入力欄で入力メソッドを呼び出さず、ゲーム向けの一括無効化は不要になった。任意で `--steam-auto-config` または `MIUNI_STEAM_AUTO_CONFIG=1` を指定すると、Steam ライブラリと `localconfig.vdf` を走査し、既存および新規インストールのゲームへ `XMODIFIERS=@im=none %command%` を冪等に追記する（他の起動オプションや既存の `XMODIFIERS=` は保持し、Steam 実行中は編集せず、手動削除は尊重し、状態は `~/.local/state/miuni/steam-auto-config.state` に保存）。`--no-steam-auto-config` / `MIUNI_NO_STEAM_AUTO_CONFIG=1` で強制オフにできる。有効にするとゲームの XIM が完全に無効になりゲーム内チャットでも Miuni を使えないため、必要な場合はそのゲームの起動オプションを削除する。
- XIM 候補ウィンドウは XWayland 内の override-redirect ウィンドウで、候補テーマと中国語／日本語フォントを再利用し、Position/Nothing スタイルでは preedit も描画する。マウスによる選択、右クリックメニュー、ホイール操作に対応する。
- X11 接続が切れた場合（XWayland の再起動など）はバックオフ付きで自動再接続する。同じ XIM 名を別の入力メソッドが既に所有している場合は奪わない。
- `--xim-name NAME` または `MIUNI_XIM_NAME` でサーバー名を変更できる（クライアントの `XMODIFIERS=@im=NAME` と一致させること）。`--no-xwayland` または `MIUNI_NO_XWAYLAND=1` で XIM を完全に無効化できる。

候補ウィンドウは niri ネイティブの input-method popup を使い、GTK/Qt に依存しない。候補のフォントは言語ごとに選ばれる：中国語は**アプリと一緒にインストールされる MiSans Medium**（`candidates.font`）、日本語は**同様にインストールされる Noto Sans CJK JP**（`candidates.japanese_font`）を使い、同じ Unicode 文字でも中日で字形標準が異なる場合に混同されないようにしている。MiSans／Noto に無い文字は**インストールされる落尘无衬（Lorchin Sans）P0/P2**へ 1 文字ずつフォールバックし、空白にならないようにしている。これらのフォントファイルは `/usr/share/fonts/miuni/` にパッケージのデータファイルとしてインストールされ、デーモンのバイナリにはコンパイルされない。設定項目が空の場合はこれらの既定フォントを自動的に使う。`--font PATH` / `--ja-font PATH`、`MIUNI_FONT_DIR` または設定項目で上書きできる。利用可能なフォントが見つからない場合に限り、ASCII ビットマップフォントへフォールバックする。

辞書も同様に `/usr/share/miuni/dicts/` へデータファイルとしてインストールされる（ソースツリーから実行する場合は `data/`）。`zh.pinyin.dictionary`、`zh.wubi.table`、`ja.dictionary` が空の場合はインストール済みの既定辞書を自動的に読み込み、パスの指定は不要。`MIUNI_DATA_DIR` で別のデータディレクトリを指定できる。

## 入力モード

Miuni には 3 つのカスタマイズ可能な入力モードがあり、**Ctrl+Space** でモード 1 → 2 → 3 を循環する。`config.toml` の `[profiles.1]`・`[profiles.2]`・`[profiles.3]`、または設定フロントエンドで設定する：

| 種類 | 動作 |
| --- | --- |
| `1+1` | 2 言語を同じ構成内で混合。異なる 2 言語が必要。 |
| `1+1+1` | 3 つの独立した単一言語スロット。内部 `slots.bindings` で切替（既定は Shift タップ）。重複可。 |
| `2+1` | 前の 2 言語を混合し、3 番目は単独言語。内部 `slots.bindings` でペアと単独を切替（既定は Shift タップ）。 |
| `mixed` | 最大 3 言語を重み付きで混合。 |

既定設定：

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
languages = ["zh:1.0", "en:1.2", "ja:0.8"]   # 中国語+英語を混合、Shift で日本語へ

[profiles.3]
kind = "mixed"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]
```

- `languages` は `language[:weight]` 形式。重みは `mixed`・`1+1`・`2+1` のペアに適用される。
- モードや内部スロットを切り替える際は、現在の候補（なければ元入力）をコミットしてから組み立てバッファをクリアする。
- `1+1` と `mixed` には内部スロットがないため `slots.bindings` は無視される。
- `profiles.bindings` の既定は `ctrl+space=cycle`、`slots.bindings` の既定は `shift-tap=cycle`。
- トリガーは `shift-tap`・`ctrl+space`・`alt+1` など（修飾キー完全一致）。アクションは `cycle`・`toggle:N,M`・`activate:N`。
- Shift タップ処理は `slots.shift_tap = "forward"`（即時・遅延なし）または `"swallow"`（単独タップを完全に隠し、組合せに小さな遅延）。
- CLI はモード 1 を設定する：`--assembly 1+1|1+1+1|2+1|mixed`、`--slots zh,en,ja`、`--mixed zh:1.0,en:1.2`、`--mode-binding ...`、`--slot-binding ...`。

## 中国語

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

- アプリと一緒にインストールされる MIT 基礎辞書 72,994 行（単字の読みと 20,000 件の高頻度語）と、万象ピイン核心辞書
  約 173 万行を統合し、Unicode 18.0 の CJK 統一表意文字の全ブロックをカバーする。
- `--traditional`（設定 `zh.traditional = true`）は中国語の候補を繁体字に変換する。
  辞書の語は語単位で変換される（`头发` → `頭髮`、`干净` → `乾淨`）、辞書外の
  単字・語は文字単位の変換表へフォールバックする。変換表は OpenCC 由来で、プロジェクトに同梱され、実行時に OpenCC に依存しない。
- 中国語はデフォルトでインストールされる **万象ピイン** 核心辞書を使う（CC BY 4.0、著作者 amzxyz。
  出典と変換方法は [`data/README.md`](data/README.md)）。更新・追加する場合は
  `miuni-dict import -l zh` でインポートして `zh.pinyin.dictionary` を設定すると、
  既定辞書の上にマージされる。
- ツーピンは現時点では自然码のみを実装している。`DoublePinyinScheme` は独立したインターフェースであり、小鶴/微軟/搜狗を追加するには scheme の実装と
  登録項目を 1 つ足すだけでよく、辞書は完全なピインのまま保存され互いに影響しない。
- 五筆は現時点では 98 版を実装している。デフォルトではインストールされる
  **水杉入力法 98 五筆辞書**（GPL-3.0 と上流の通知、詳細は
  [`data/README.md`](data/README.md)）を使う。`WubiVersion` も同じく独立した
  インターフェースであり、他のバージョンを追加するにはバージョン実装とコード表を足すだけである。
- `zh.wubi.table` が非空なら既定の五筆辞書を置き換える。独自コード表は
  `code<TAB>surface<TAB>weight` 形式で書く。

## 日本語

```sh
# 平文式（默认）
cargo run -p miuni-daemon -- --slots ja,ja,ja

# 训令式 / 日本式
cargo run -p miuni-daemon -- --slots ja,ja,ja --romaji kunrei
cargo run -p miuni-daemon -- --slots ja,ja,ja --romaji nihon

# 汉字候选输出旧字体（kyūjitai）
cargo run -p miuni-daemon -- --slots ja,ja,ja --kyujitai
```

- 入力表はヘボン式・訓令式・日本式のいずれの綴りも受け付ける：`shi/si`、`chi/ti`、`tsu/tu`、
  `fu/hu`、`ja/zya` がすべて使え、標準を変えても筋肉記憶が無効にならない。
- `--kyujitai`（設定 `ja.kyujitai = true`）は日本語漢字の候補を旧字体に変換する：
  `広島` → `廣島`、`学校` → `學校`。かな・長音・句読点はそのまま維持される。
- 小文字では平仮名を出力する：`kani` → `かに`。
- Shift を押したままにするか Caps Lock を有効にすると全角カタカナを出力する：`KANI` → `カニ`。XKB は
  どちらの場合も大文字のキーシンボルを報告するため、追加のプロトコル状態は不要である。
- `--no-katakana-shift` でカタカナモードを無効にできる。
- 日本語はデフォルトでインストールされる **Mozc** OSS 全量辞書を使う（BSD-3-Clause と IPAdic などの
  通知を含む）。そのため、インストール直後からかな → 漢字変換ができる。`ja.dictionary`
  が非空の場合は自分のインポート結果で置き換える。
- 変換はまだ文節・語単位であり、かな → 漢字の文単位変換は行わない。

## 辞書のインポート

中国語・日本語の辞書はインストールパッケージに含まれ既定の辞書として自動設定されるため、通常のインストールではインポートもパス設定も不要である。
`miuni-dict` は更新・置き換え・独自データの取り込みに使う。デフォルト形式は言語ごとに
選ばれる：

```sh
# 中国語：Rime 形式 YAML（任意、既定辞書の上にマージ）
cargo run -p miuni-dict-cli -- import -l zh \
  -i zi.dict.yaml -o data/local/zh-wanxiang.tsv

# 日本語：Mozc（任意、既定 Mozc 辞書を置き換え）
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary00.txt -o data/local/ja-mozc.tsv

# Mozc の dictionary00..09 はディレクトリごと渡せる
cargo run -p miuni-dict-cli -- import -l ja \
  -i dictionary_oss/ -o data/local/ja-mozc.tsv
```

- `-l zh` はデフォルトで `rime` 形式 + CJK 統一表意文字フィルタ。
- `-l ja` はデフォルトで `mozc` 形式 + 漢字／かなフィルタ。
- `--format generic-tsv`、`--filter none` もサポートしている。
- インポート結果は Miuni の TSV そのもの：`code<TAB>surface<TAB>weight`。
- インポータ自身はデータをダウンロードしない。パッケージデータの上流・コミット・
  ライセンスは [`data/README.md`](data/README.md) に記録している。

設定ファイルで既定辞書を上書きする：

```toml
[zh.pinyin]
# インストール済みの MIT + 万象ピイン辞書の上にマージ
dictionary = "data/local/zh-wanxiang.tsv"

[zh.wubi]
version = "98"
# 空 = インストール済みの水杉 98 五筆辞書；非空なら置き換え
table = "data/local/my-wubi.tsv"

[ja]
# 非空なら既定 Mozc 辞書を置き換え；空 = インストール済み全量 Mozc
dictionary = "data/local/ja-mozc.tsv"
```

既定の Mozc 辞書では、小文字のローマ字は先にかなへ変換されてから辞書を引く：`kani` → `蟹`（候補には `かに` も残る）。
Shift/Caps Lock を押したままの場合は引き続きカタカナを強制出力し、漢字は引かない。

## 個人辞書

名前付きの個人辞書を複数作成でき、それぞれ別にインポートして互いに上書きしない：

```sh
# 创建
cargo run -p miuni-dict-cli -- user create 工作

# 导入已有 TSV（多个 --input 可合并）
cargo run -p miuni-dict-cli -- user import 工作 -i my-words.tsv -l zh
# Rime 形式 YAML / Mozc もインポートできる
cargo run -p miuni-dict-cli -- user import 工作 -i zi.dict.yaml -l zh -f rime

# 单条添加
cargo run -p miuni-dict-cli -- user add 工作 nihao 你好

# 查看 / 删除 / 改名 / 删除整个词库
cargo run -p miuni-dict-cli -- user list
cargo run -p miuni-dict-cli -- user delete 工作 你好
cargo run -p miuni-dict-cli -- user rename 工作 新名字
cargo run -p miuni-dict-cli -- user remove 工作
```

各辞書は独立したディレクトリになる：

```text
~/.local/share/miuni/dicts/工作/
  meta.toml   # name / language / priority / enabled
  dict.tsv    # code<TAB>surface<TAB>weight
```

設定：

```toml
[user_dict]
enabled = true
dir = ""              # 留空 = $XDG_DATA_HOME/miuni/dicts
default = "personal"  # 右键操作写入这个词库
```

候補ウィンドウでの操作：

- **候補語を右クリック**するとメニューが開く：`删除「词」`（語を削除）、`置顶「词」`（語を先頭へ）。
- 候補語を左クリックするとそのままコミットする。
- **候補ウィンドウ上でマウスホイールを回す**と上下でハイライト行を移動する。
  左右のホイールは候補を変更しない。ポインタが候補ウィンドウ上にある間、
  ホイールは下のアプリへ渡らない。Wayland ではクライアントがポインタを
  グローバルに捕捉できないため、ポインタが候補ウィンドウを離れると
  ホイールはアプリのものに戻る。
- 環境がポインタイベントを入力法の候補ウィンドウへ渡していない場合は、`Menu` キーまたは `Shift+F10` で同じメニューを開ける。
- **システム辞書に既に存在する語は削除も先頭化もされず**、「システム辞書に属する」と通知される。
- 削除は個人辞書にのみ影響する。先頭化は現在の元コードと候補語を `user_dict.default` に書き込み、最高の重みを与える。
- 個人辞書は自動的にホットリロードされる。ファイルを変更・削除すると、次のキー押下／アクティブ時に反映される。

## 各モードの詳細

- **`1+1`**：2 言語を同じ preedit 内で混合デコードする。例：`kind = "1+1"`、`languages = ["zh:1.0", "en:1.2"]`。
- **`1+1+1`**：3 言語が独立した単一言語スロット。`Shift`（またはカスタム `slots.bindings`）でローテーションし混成しない。
- **`2+1`**：前の 2 言語を混合し（中国語+英語など）、3 番目は単独言語。`Shift` で混合ペアと単独言語を切り替える。論理スロット `0` がペア、`1` が単独言語。
- **`mixed`**：最大 3 種の異なる言語を重み付きで同一 preedit 内で競合。`composition.language_weight` が重み全体の強度、`composition.switch_penalty` が区内言語切替コストを制御する。

言語と重みは各モードごとに自由に設定できる。`Ctrl+Space` でモード 1/2/3 を循環する（`profiles.bindings` で変更可能）。

## ホットリロード

デフォルトで有効。設定ファイル、ピイン／五筆／日本語辞書、フォントを変更すると、**次のキー押下時または入力欄の再アクティブ時に**自動でリロードされ、再起動は不要：

- 監視対象：設定ファイル、`zh.pinyin.dictionary`、`zh.wubi.table`、`ja.dictionary`、`candidates.font`、`candidates.japanese_font`。
- コマンドライン引数はリロード後にもう一度適用されるため、`--mixed` などの起動時引数が設定ファイルに意図せず上書きされることはない。
- リロード時はまず現在の候補をコミットしてから調整器を再構築し、文字の欠落を防ぐ。
- 無効化：`--no-reload` または設定 `reload.enabled = false`。
- 起動時に設定ファイルが存在しなくても構わない。後から現れればホットロードされる。

## U / V モード

2 つの一時モード。デフォルトでは組合せキーで入り、トリガーキーは他の組合せや単独キーに変更できる：

```toml
[modes.u]
enabled = true
trigger = "enter+u"   # ctrl+u、alt+u、単独の u も可
cjk_only = true

[modes.v]
enabled = true
trigger = "enter+v"   # ctrl+v、alt+v、単独の v も可
symbols = true
```

- **U モード**：Unicode のコードポイントを入力する。`Enter` を押しながら `U` を押した後 `4e00` と入力すると候補は `一`。Space/Enter でコミット、Esc で終了、Backspace で削除する。
  - `cjk_only = true` の場合は CJK 統一表意文字のみを受け付ける。false にすれば任意の Unicode 文字を入力できる。
  - `u+4e00` という書き方も受け付ける。
- **V モード**：数字／日付／時刻／記号の変換。
  - `123` → `一百二十三` / `壹佰贰拾叁`
  - `123.45` → `一百二十三点四五`
  - `2026-12-13` → `二〇二六年十二月十三日`
  - `12:30` → `十二点三十分`
  - 単体の数字 `1`–`9` → 記号グループ（`v1` は句読点、`v3` は数学記号など）
  - Space/Enter でコミット、Tab で候補を切り替え、Esc で終了する。
- 単独キーでのトリガー（例：`trigger = "u"`）は組み立てバッファが空のときだけ有効で、ピイン／英語の入力を中断しない。代わりに、区の先頭でその文字を直接入力することはできない。
- デフォルトの `enter+u` / `enter+v` は入力法の有効中に吸収される（Enter を押しながら U/V を押す。Enter はアプリへ送られない）。`ctrl+u` / `ctrl+v`、`alt+u` / `alt+v` または単独キーにも変更できる。
- トリガーキーを変更すれば、ホットリロードですぐ反映される。

## niri プロトコルプローブ

```sh
# 查看当前 Wayland 会话暴露的全局接口
cargo run -p miuni-probe -- --list

# 启动输入法探针，然后焦点移到任意支持 text-input-v3 的输入框
cargo run -p miuni-probe
```

プローブは以下を行う：

1. `zwp_input_method_manager_v2` にバインドする。
2. 入力法と virtual keyboard を作成する。
3. テキスト入力がアクティブなときに keyboard grab を要求する。
4. 物理キーと修飾キーをそのまま転送し、ループ防止経路を検証する。
5. surrounding text、content type、serial などの状態を出力する。

`--once` は最初の完全なアクティブフレームを受信した後に終了する。

## CJK 統一表意文字の基準

東アジア文字モジュールはすべて `miuni-cjk` を共有し、Unicode 18.0 の **CJK 統一表意文字**
ブロック（`Blocks-18.0.0.txt`）のみを認める：

- 基本面 `U+4E00–9FFF`、拡張 A〜J（`2EBF0–2EE5F`、`323B0–3347F` を含む）。
- 互換表意文字（`F900–FAFF`、`2F800–2FA1F`）は含まない。統一文字の表示上の変種であるため。
- 辞書インポート時は 1 文字ずつ検証し、非統一表意文字はそのまま破棄する。

したがって中国語、日本語漢字、韓国語漢字、ベトナム語喃字、方塊壮字はすべて同じ範囲表を通る。言語を追加しても
文字判定を変える必要はない。ピイン辞書はすでに全 11 ブロックをカバーしている。

## 言語事前分布のベースライン

```sh
cargo run --release -p miuni-langid-eval
```

評価ツールは以下を行う：

1. 言語プール（現在は `zh, ja, en, ko`）の各言語について scorer を 1 つずつ学習する。
2. 3 段階の証拠を比較する：純粋な n-gram、音節表の追加、辞書の追加。
3. プール中の 3 言語選択・2 言語選択を列挙し、同じ scorer の集まりで自由に組み立てる。
4. キーごとの遅延を出力し、`2+1` と `1+1+1` のフラット化等価を検証する。

音節表と辞書は**断片レベル**の証拠で、各言語の scorer に取り付けられ格辺で効く。
バイトレベルの事前分布は言語確率のみを担う。3つを重ねた結果、3 言語選択のマクロ平均は 82.18% から 87.72% に向上した。

組み立ては加重付きの合成木である：`1`、`1+1`、`2+1`、`1+1+1` は同じ構造で、組み合わせは列挙しない。
言語を追加するには、データと scorer を 1 つ足すだけである。

結果は [`docs/langid-backend.md`](docs/langid-backend.md) を参照。事前分布はまだ daemon でデフォルト有効にはなっていない。

## 設定項目

すべての設定可能項目は `miuni-config` に集約されており、設定ファイルと設定 UI の単一の情報源である：

```sh
# 打印全部可设置项（JSON，供前端生成表单）
cargo run -q -p miuni-config --bin miuni-config-schema -- json

# 打印可读的选项表（docs/config.md 就是它生成的）
cargo run -q -p miuni-config --bin miuni-config-schema -- markdown

# 打印当前生效配置
cargo run -q -p miuni-daemon -- --print-config
```

各オプションには、ドット区切りのパス、型、範囲、デフォルト値、説明、有効かどうか、再起動が必要かどうかが付く。
オプション一覧は [`docs/config.md`](docs/config.md) を参照。

### 設定ファイル

デフォルトでは `$MIUNI_CONFIG`、なければ `$XDG_CONFIG_HOME/miuni/config.toml`、それもなければ
`~/.config/miuni/config.toml` を読み取る。完全な例は [`config.example.toml`](config.example.toml) を参照：

```sh
# 指定文件
cargo run -p miuni-daemon -- --config ~/.config/miuni/config.toml

# 忽略配置文件，只用默认值
cargo run -p miuni-daemon -- --no-config
```

優先順位は **内蔵デフォルト < 設定ファイル < コマンドライン**。例：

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

候補ウィンドウは Material 3 で描画する：ライト／ダークの配色、角丸パネル、
選択行のトーナルな pill。ライトテーマのアクセントは `#66CCFF` で、その他の
面色もそれに合わせて調整している。候補ウィンドウはディスプレイのスケール
（1.25／1.5 などの分数スケーリングを含む）で高解像度バッファを描画し、
`set_buffer_scale` で提示するため文字がぼやけない。`theme = "auto"` は
デスクトップに追従する（GTK 設定、GNOME の `color-scheme`、freedesktop portal
の順。`MIUNI_POPUP_THEME=light|dark` で強制可能）。色を `0x00000000` のままに
するとテーマ色を使う。

未知のキー、未知のセクション、型エラー、未知の列挙値は起動を失敗させる。パス型のフィールドは `~/` をサポートする。

実行時にも同じキーで上書きできる。例えば：

```sh
cargo run -p miuni-daemon -- --slots zh,ja,en --shift-tap swallow
```

## ワークスペース

```text
crates/miuni-core       共享类型
crates/miuni-module    输入方案模块接口、格边、LanguagePrior
crates/miuni-lattice   多语言 top-K 格解码
crates/miuni-cjk       CJK 统一表意文字区段（Unicode 18.0）
crates/miuni-data      インストール済み辞書・フォントを実行時に探索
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
crates/miuni-xim       組み込み XIM サーバーと XWayland 候補ウィンドウ
apps/miuni-probe       niri/Wayland 协议探针
apps/miuni-daemon      standalone 输入法
apps/miuni-dict        词典导入 CLI（Rime 风格 YAML / Mozc / 通用 TSV）
apps/miuni-keytest     低层 virtual-keyboard 测试工具
apps/miuni-langid-eval 语言先验准确率与延迟评估
data/                  可再分发的词典数据与许可证
tools/                 码表导入脚本
```

プロトコル XML は wlroots 由来で、プロトコル仕様としてのみ使用する。出典とライセンスは
[`protocols/README.md`](protocols/README.md) を参照。
