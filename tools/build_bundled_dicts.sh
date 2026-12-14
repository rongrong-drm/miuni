#!/usr/bin/env bash
# Rebuild the bundled Chinese (Wanxiang), Wubi (Shuishan) and Japanese (Mozc)
# dictionaries.
#
#   tools/build_bundled_dicts.sh
#
# Requirements: curl, Python 3 and a Rust toolchain.
# The upstream commits are pinned so the generated TSVs are reproducible.
# Wanxiang only needs its licence copied; Shuishan Wubi keeps its raw source
# files for GPL-3.0 source availability. Mozc is not saved in full; only its
# licence and data notice are copied.
#
# Outputs:
#   data/zh-wanxiang.tsv                         Wanxiang Pinyin core dicts
#   data/wubi-shuishan.tsv                       Shuishan Wubi 98 table
#   data/ja-mozc.tsv                             Mozc OSS dictionary
#   data/upstream/shuishan-wubi/*                unmodified Shuishan Wubi sources
#   data/licenses/wanxiang-CC-BY-4.0.txt         Wanxiang CC BY 4.0 text
#   data/licenses/shuishan-wubi-*.txt            Shuishan upstream license texts
#   data/licenses/mozc-*.txt                     Mozc and dictionary notices
set -euo pipefail

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
wanxiang_commit=f9aca0d3e2c578fc1d471454d6ff06832f124e55
shuishan_commit=864af0c905534cedc4643e21c9f7f69c085d0499
wubi98_unlicense_commit=6b8b6fb9d3c34e0d5e3b17211e1f1c100e7eb697
mozc_commit=40437a0731f6b358a5478b74f346e8c121c37342

command -v curl >/dev/null || { echo "curl is required" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM

echo "building miuni-dict"
miuni_dict=(cargo run --quiet --release -p miuni-dict-cli --)

# --- Wanxiang Pinyin ---------------------------------------------------------
# These are the seven dictionaries imported by the default upstream schema
# (amzxyz/rime-wanxiang wanxiang.dict.yaml): zi, jichu, cuoyin, duoyin,
# diming, mingren and yiren.
wanxiang_dir="$work/wanxiang"
mkdir -p "$wanxiang_dir" "$root/data/licenses"
wanxiang_names=(zi jichu cuoyin duoyin diming mingren yiren)
wanxiang_inputs=()
echo "downloading Wanxiang Pinyin core dictionaries at $wanxiang_commit"
for name in "${wanxiang_names[@]}"; do
    curl -fsSL \
        "https://raw.githubusercontent.com/amzxyz/rime-wanxiang-data/$wanxiang_commit/dicts/$name.dict.yaml" \
        -o "$wanxiang_dir/$name.dict.yaml"
    wanxiang_inputs+=(-i "$wanxiang_dir/$name.dict.yaml")
done
curl -fsSL \
    "https://raw.githubusercontent.com/amzxyz/rime-wanxiang-data/$wanxiang_commit/LICENSE" \
    -o "$root/data/licenses/wanxiang-CC-BY-4.0.txt"

# Upstream jichu.dict.yaml line 1555279 has a malformed weight "10s"; correct
# that single typo so it parses as the intended integer weight 10.
sed -i $'s/\t10s$/\t10/' "$wanxiang_dir/jichu.dict.yaml"

echo "converting Wanxiang Pinyin to Miuni TSV"
"${miuni_dict[@]}" import -l zh "${wanxiang_inputs[@]}" -o "$work/zh-wanxiang.tsv"
{
    cat <<EOF
# Miuni bundled Chinese pinyin dictionary.
# Source: 万象拼音 / Wanxiang Pinyin data, https://github.com/amzxyz/rime-wanxiang-data
# Upstream branch: wanxiang
# Upstream commit: $wanxiang_commit
# Upstream files: dicts/{zi,jichu,cuoyin,duoyin,diming,mingren,yiren}.dict.yaml
#                 (the seven dictionaries imported by the default Wanxiang schema)
# License: CC BY 4.0, author amzxyz; attribution and full text in
#          data/licenses/wanxiang-NOTICE.txt and data/licenses/wanxiang-CC-BY-4.0.txt.
# Changes: one upstream malformed weight ("10s" -> "10") corrected, tone marks
#          removed and syllable spaces joined, duplicate code/surface rows
#          merged keeping the maximum weight, filtered to CJK unified
#          ideographs by miuni-dict. Regenerate with tools/build_bundled_dicts.sh.
# code<TAB>surface<TAB>weight
EOF
    awk '!/^#/' "$work/zh-wanxiang.tsv"
} > "$root/data/zh-wanxiang.tsv"

# --- Shuishan Wubi 98 --------------------------------------------------------
shuishan_dir="$root/data/upstream/shuishan-wubi"
mkdir -p "$shuishan_dir"
echo "downloading Shuishan Wubi 98 sources at $shuishan_commit"
curl -fsSL \
    "https://raw.githubusercontent.com/metasequoiaime/msime-dictionary/$shuishan_commit/sources/wubi/wubi98.txt" \
    -o "$shuishan_dir/wubi98.txt"
curl -fsSL \
    "https://raw.githubusercontent.com/metasequoiaime/msime-dictionary/$shuishan_commit/sources/wubi/wubi98-fcitx.txt" \
    -o "$shuishan_dir/wubi98-fcitx.txt"
curl -fsSL \
    "https://raw.githubusercontent.com/metasequoiaime/msime-dictionary/$shuishan_commit/sources/wubi/wubi98-supplement.txt" \
    -o "$shuishan_dir/wubi98-supplement.txt"
curl -fsSL \
    "https://raw.githubusercontent.com/fcitx/fcitx5-table-extra/dbc7154a7f0b9fc04313160ae8066ed4d8cbc446/LICENSES/GPL-3.0-or-later.txt" \
    -o "$root/data/licenses/shuishan-wubi-GPL-3.0.txt" || \
    curl -fsSL \
        "https://raw.githubusercontent.com/fcitx/fcitx5-table-extra/dbc7154a7f0b9fc04313160ae8066ed4d8cbc446/LICENSE" \
        -o "$root/data/licenses/shuishan-wubi-GPL-3.0.txt"
curl -fsSL \
    "https://raw.githubusercontent.com/yanhuacuo/98wubi-tables/$wubi98_unlicense_commit/LICENSE" \
    -o "$root/data/licenses/shuishan-wubi-UNLICENSE.txt"

echo "converting Shuishan Wubi 98 to Miuni TSV"
python3 tools/import_shuishan_wubi.py \
    --main "$shuishan_dir/wubi98.txt" \
    --fcitx "$shuishan_dir/wubi98-fcitx.txt" \
    --supplement "$shuishan_dir/wubi98-supplement.txt" \
    --output "$work/wubi-shuishan.tsv"
{
    cat <<EOF
# Miuni bundled Wubi 98 dictionary.
# Source: 水杉输入法词库 / Shuishan IME dictionary,
#         https://github.com/metasequoiaime/msime-dictionary
# Upstream commit: $shuishan_commit
# Upstream files: sources/wubi/wubi98.txt,
#                 sources/wubi/wubi98-fcitx.txt,
#                 sources/wubi/wubi98-supplement.txt
# Upstream of wubi98.txt: yanhuacuo/98wubi-tables commit
#                 $wubi98_unlicense_commit (Unlicense)
# Upstream of wubi98-fcitx.txt: fcitx/fcitx5-table-extra commit
#                 dbc7154a7f0b9fc04313160ae8066ed4d8cbc446 (GPL-3.0-or-later)
# License: GPL-3.0 (and the upstream notices listed in
#          data/licenses/shuishan-wubi-NOTICE.txt); license texts are in
#          data/licenses/shuishan-wubi-*.txt. Unmodified upstream files are kept
#          in data/upstream/shuishan-wubi/.
# Changes: Shuishan's Wubi 98 table layout reproduced by
#          tools/import_shuishan_wubi.py: main table rows ranked in 10-point
#          steps within each code, unseen Fcitx rows appended at weight 1,
#          phrase supplement appended with its weights, filtered to CJK Basic
#          ideographs; duplicate code/surface rows keep the maximum weight.
#          Regenerate with tools/build_bundled_dicts.sh.
# code<TAB>surface<TAB>weight
EOF
    cat "$work/wubi-shuishan.tsv"
} > "$root/data/wubi-shuishan.tsv"

# --- Mozc --------------------------------------------------------------------
echo "downloading Mozc dictionary at $mozc_commit"
mkdir -p "$work/mozc"
for index in 0 1 2 3 4 5 6 7 8 9; do
    curl -fsSL \
        "https://raw.githubusercontent.com/google/mozc/$mozc_commit/src/data/dictionary_oss/dictionary0$index.txt" \
        -o "$work/mozc/dictionary0$index.txt"
done
curl -fsSL \
    "https://raw.githubusercontent.com/google/mozc/$mozc_commit/LICENSE" \
    -o "$root/data/licenses/mozc-BSD-3-Clause.txt"
curl -fsSL \
    "https://raw.githubusercontent.com/google/mozc/$mozc_commit/src/data/dictionary_oss/README.txt" \
    -o "$root/data/licenses/mozc-dictionary-NOTICE.txt"

echo "converting Mozc to Miuni TSV"
"${miuni_dict[@]}" import -l ja -i "$work/mozc" -o "$work/ja-mozc.tsv"
{
    cat <<EOF
# Miuni bundled Japanese dictionary.
# Source: Mozc OSS dictionary, https://github.com/google/mozc
# Upstream commit: $mozc_commit
# Upstream files: src/data/dictionary_oss/dictionary00.txt .. dictionary09.txt
# License: BSD-3-Clause (Mozc) plus IPAdic, ICOT and Okinawa dictionary notices;
#          see data/licenses/mozc-BSD-3-Clause.txt and
#          data/licenses/mozc-dictionary-NOTICE.txt.
# Changes: converted to TSV by miuni-dict with weight = 1_000_000 - cost,
#          filtered to Japanese text. Regenerate with tools/build_bundled_dicts.sh.
# code<TAB>surface<TAB>weight
EOF
    awk '!/^#/' "$work/ja-mozc.tsv"
} > "$root/data/ja-mozc.tsv"

echo
wc -l "$root/data/zh-wanxiang.tsv" "$root/data/wubi-shuishan.tsv" "$root/data/ja-mozc.tsv"
