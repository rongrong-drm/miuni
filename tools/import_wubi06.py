#!/usr/bin/env python3
"""Download and convert the New Century wubi table to Miuni TSV.

The upstream table (CNMan/UnicodeCJK-WuBi06) covers every CJK Unified
Ideograph block, including extensions, which is exactly the character set
Miuni targets. Its copyright notice says all rights belong to 王码公司 and
forbids commercial use, so Miuni does not use it for its bundled dictionary;
Miuni now bundles Shuishan's Wubi 98 table instead (see data/README.md). This
script remains an opt-in convenience for personal use only if you want a
separate New Century table; you are responsible for complying with the
upstream terms.

Usage:
    tools/import_wubi06.py [--output data/local/wubi-new-century.tsv]
    tools/import_wubi06.py --input-dir /path/to/UnicodeCJK-WuBi06

With --input-dir, no network access is used. Without it, the block files are
downloaded from GitHub.

Output format is `code<TAB>surface<TAB>weight`, the same format the pinyin
dictionary uses. Weight is a fixed 1 for all rows; ordering inside a code is
by Unicode code point. Replace it with your own frequency table if you have
one.
"""

from __future__ import annotations

import argparse
import re
import sys
import urllib.request
from pathlib import Path

BLOCKS = [
    "CJK.txt",
    "CJK-A.txt",
    "CJK-B.txt",
    "CJK-C.txt",
    "CJK-D.txt",
    "CJK-E.txt",
    "CJK-F.txt",
    "CJK-G.txt",
    "CJK-H.txt",
    "CJK-I.txt",
    "CJK-J.txt",
]

BASE_URL = "https://raw.githubusercontent.com/CNMan/UnicodeCJK-WuBi06/master/"
LINE = re.compile(r"^U\+([0-9A-Fa-f]+)\t(.)\t([a-z]+)\s*$")

# Unicode 18.0 CJK Unified Ideographs blocks.
CJK_RANGES = [
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0x20000, 0x2A6DF),
    (0x2A700, 0x2B73F),
    (0x2B740, 0x2B81F),
    (0x2B820, 0x2CEAF),
    (0x2CEB0, 0x2EBEF),
    (0x2EBF0, 0x2EE5F),
    (0x30000, 0x3134F),
    (0x31350, 0x323AF),
    (0x323B0, 0x3347F),
]


def is_unified(cp: int) -> bool:
    return any(first <= cp <= last for first, last in CJK_RANGES)


def read_block(name: str, input_dir: Path | None) -> str:
    if input_dir is not None:
        return (input_dir / name).read_text(encoding="utf-8")
    with urllib.request.urlopen(BASE_URL + name, timeout=60) as response:
        return response.read().decode("utf-8")


def load_frequencies(path: Path | None) -> dict[str, int]:
    """Use the bundled pinyin dictionary as a frequency source for ranking."""
    if path is None or not path.exists():
        return {}
    frequencies: dict[str, int] = {}
    with path.open(encoding="utf-8") as file:
        for line in file:
            if line.startswith("#") or "\t" not in line:
                continue
            fields = line.rstrip("\n").split("\t")
            if len(fields) < 3:
                continue
            surface = fields[1]
            try:
                weight = int(fields[2])
            except ValueError:
                continue
            frequencies[surface] = max(frequencies.get(surface, 0), weight)
    return frequencies


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        default="data/local/wubi-new-century.tsv",
        help="output TSV path",
    )
    parser.add_argument(
        "--input-dir",
        help="directory containing CJK*.txt from UnicodeCJK-WuBi06",
    )
    parser.add_argument(
        "--pinyin-data",
        default="data/zh-pinyin.tsv",
        help="pinyin dictionary used to rank common characters",
    )
    args = parser.parse_args()

    input_dir = Path(args.input_dir) if args.input_dir else None
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    frequencies = load_frequencies(
        Path(args.pinyin_data) if args.pinyin_data else None
    )

    rows: dict[tuple[str, str], int] = {}
    skipped = 0
    for block in BLOCKS:
        try:
            text = read_block(block, input_dir)
        except Exception as error:  # noqa: BLE001 - report and continue
            print(f"warning: cannot read {block}: {error}", file=sys.stderr)
            continue
        for line in text.splitlines():
            match = LINE.match(line)
            if not match:
                continue
            cp = int(match.group(1), 16)
            surface = match.group(2)
            code = match.group(3)
            if not is_unified(cp) or len(code) > 4:
                skipped += 1
                continue
            rows[(code, surface)] = max(rows.get((code, surface), 0), frequencies.get(surface, 1))

    with output.open("w", encoding="utf-8") as file:
        file.write(
            "# New Century wubi table imported from CNMan/UnicodeCJK-WuBi06.\n"
            "# Copyright belongs to 王码公司; personal use only. Miuni's bundled table\n"
            "# comes from Shuishan's Wubi 98 dictionary instead.\n"
            "# code<TAB>surface<TAB>weight\n"
        )
        for (code, surface), weight in sorted(
            rows.items(), key=lambda item: (item[0][0], -item[1], item[0][1])
        ):
            file.write(f"{code}\t{surface}\t{weight}\n")

    print(f"wrote {len(rows)} rows to {output} ({skipped} skipped)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
