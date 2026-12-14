#!/usr/bin/env python3
"""Convert Shuishan's Wubi 98 sources to Miuni TSV.

The Shuishan IME dictionary repository (metasequoiaime/msime-dictionary)
ships three files for its Wubi 98 (98 版五笔) table under sources/wubi/:

* wubi98.txt: the 98 Wubi main table (UTF-16LE with BOM, CRLF). Each line is
  `surface<TAB>code` with no weight; earlier lines under one code rank ahead of
  later ones. It is the 98wubi-tables `98五笔含词表-【单义】.txt` under Unlicense.
* wubi98-fcitx.txt: Fcitx5 table-extra's 98 Wubi table (GPL-3.0-or-later).
  Only `code surface` rows whose (code, surface) pair is not already present
  are appended, each with weight 1.
* wubi98-supplement.txt: Shuishan's generated phrase supplement
  (`surface<TAB>code<TAB>weight`), appended after the first two tables.

Weights for the main table are assigned exactly like Shuishan's builder: each
code's first candidate gets 10 * the number of candidates under that code, then
decreasing by 10 in file order. All CJK unified ideographs are filtered to the
Basic block (U+4E00..U+9FFF), matching Shuishan's filter. Duplicate
code/surface pairs keep the maximum weight.

Usage:
    tools/import_shuishan_wubi.py \
        --main data/upstream/shuishan-wubi/wubi98.txt \
        --fcitx data/upstream/shuishan-wubi/wubi98-fcitx.txt \
        --supplement data/upstream/shuishan-wubi/wubi98-supplement.txt \
        --output data/wubi-shuishan.tsv
"""

from __future__ import annotations

import argparse
from collections import Counter
from pathlib import Path

WEIGHT_STEP = 10
BASIC_FIRST = 0x4E00
BASIC_LAST = 0x9FFF


def is_basic_word(word: str) -> bool:
    return bool(word) and all(BASIC_FIRST <= ord(ch) <= BASIC_LAST for ch in word)


def valid_code(code: str) -> bool:
    return 1 <= len(code) <= 4 and all("a" <= ch <= "y" for ch in code)


def parse_main(data: bytes) -> list[tuple[str, str, int]]:
    text = data.decode("utf-16")
    parsed: list[tuple[str, str]] = []
    seen: set[tuple[str, str]] = set()
    for line in text.splitlines():
        if line.startswith("\ufeff"):
            line = line[1:]
        columns = line.split("\t")
        if len(columns) != 2:
            continue
        surface, code = columns
        if not surface or not valid_code(code):
            continue
        key = (code, surface)
        if key in seen:
            continue
        seen.add(key)
        parsed.append(key)

    remaining = Counter(code for code, _ in parsed)
    rows: list[tuple[str, str, int]] = []
    for code, surface in parsed:
        weight = remaining[code] * WEIGHT_STEP
        remaining[code] -= 1
        rows.append((code, surface, weight))
    return rows


def parse_fcitx(text: str, seen: set[tuple[str, str]]) -> list[tuple[str, str, int]]:
    rows: list[tuple[str, str, int]] = []
    in_data = False
    for line in text.splitlines():
        if line == "[Data]":
            in_data = True
            continue
        if not in_data:
            continue
        if " " not in line:
            continue
        raw_code, raw_surface = line.split(" ", 1)
        code = raw_code.strip()
        surface = raw_surface.strip()
        if not surface or not valid_code(code):
            continue
        key = (code, surface)
        if key in seen:
            continue
        seen.add(key)
        rows.append((code, surface, 1))
    return rows


def parse_supplement(text: str) -> list[tuple[str, str, int]]:
    rows: list[tuple[str, str, int]] = []
    for line in text.splitlines():
        if not line or line.startswith("#"):
            continue
        columns = line.split("\t")
        if len(columns) < 3:
            continue
        surface, code, raw_weight = columns[:3]
        try:
            weight = int(raw_weight)
        except ValueError:
            continue
        if weight < 0 or not valid_code(code) or not is_basic_word(surface):
            continue
        rows.append((code, surface, weight))
    return rows


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--main", required=True, help="wubi98.txt path")
    parser.add_argument("--fcitx", required=True, help="wubi98-fcitx.txt path")
    parser.add_argument("--supplement", required=True, help="wubi98-supplement.txt path")
    parser.add_argument("--output", required=True, help="output Miuni TSV path")
    args = parser.parse_args()

    main_rows = parse_main(Path(args.main).read_bytes())
    seen = {(code, surface) for code, surface, _ in main_rows}
    fcitx_rows = parse_fcitx(Path(args.fcitx).read_text(encoding="utf-8"), seen)
    supplement_rows = parse_supplement(Path(args.supplement).read_text(encoding="utf-8"))

    merged: dict[tuple[str, str], int] = {}
    for code, surface, weight in main_rows + fcitx_rows + supplement_rows:
        if not is_basic_word(surface):
            continue
        key = (code, surface)
        merged[key] = max(merged.get(key, 0), weight)

    rows = sorted(
        ((code, surface, weight) for (code, surface), weight in merged.items()),
        key=lambda item: (item[0], -item[2], item[1]),
    )

    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("w", encoding="utf-8") as file:
        for code, surface, weight in rows:
            file.write(f"{code}\t{surface}\t{weight}\n")

    print(f"wrote {len(rows)} rows to {output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
