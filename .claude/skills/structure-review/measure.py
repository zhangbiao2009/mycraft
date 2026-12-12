#!/usr/bin/env python3
"""Measure mycraft's structure: file sizes (code vs tests), who uses whom, long functions.

Usage: python3 -I measure.py <repo>   (prints Markdown to stdout)
"""
import os
import re
import sys
from collections import defaultdict

# 只看非测试代码：这个项目的测试一律写在文件末尾的 #[cfg(test)] mod tests { ... } 里，
# 所以"第一个这样的测试模块之前"就是正式代码；整个文件只给测试用的（开头写着 #![cfg(test)]，
# 比如 mobs/testing.rs）全算测试。结构好不好看的是正式代码，测试多是好事，不算进"太大"。
TEST_MARK = "#[cfg(test)]"
TEST_FILE = "#![cfg(test)]"
LONG_FN = 60  # 超过这么多行的函数列出来：长函数往往一个函数里做了好几件事
# 这些外部库连着窗口、显卡、声卡、网络和线程。纯逻辑模块用了它们，就说明规则和"接线"混在一起了
OUTSIDE = ["winit", "wgpu", "cpal", "std::net", "std::thread"]

FN_RE = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?(const\s+)?fn\s+(\w+)")


def strip_comments_and_strings(line):
    """去掉字符串和 // 注释再找引用：注释里讲"wgpu 的深度范围"不等于真的用了 wgpu。"""
    line = re.sub(r'"(\\.|[^"\\])*"', '""', line)
    return line.split("//", 1)[0]


def touches(text, outside):
    """正式代码有没有真的用到某个外部库：crate 名后面跟 ::，或者 std 的成组 use 里有它。"""
    if outside.startswith("std::"):
        name = outside[len("std::"):]
        return bool(re.search(r"\bstd::" + name + r"\b", text)
                    or re.search(r"\bstd::\{[^}]*\b" + name + r"\b", text))
    return bool(re.search(r"\b" + outside + r"::", text))


def module_of(rel):
    """src 下的相对路径 → 顶层模块名：net/link.rs → net，app/frame.rs → app，main.rs → main。"""
    parts = rel.split(os.sep)
    return parts[0][:-3] if len(parts) == 1 else parts[0]


def crate_uses(text):
    """正式代码里用到的 crate:: 顶层模块，包括 use crate::{a, b::c} 这种成组的写法。"""
    used = set(re.findall(r"crate::([a-z_]\w*)", text))
    for m in re.finditer(r"crate::\{", text):
        # 成组的 use 可能跨行、可能嵌套大括号：数括号找到结尾，只取每一项开头的名字
        depth, i, item, items = 1, m.end(), "", []
        while i < len(text) and depth:
            c = text[i]
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
            if depth == 1 and c == ",":
                items.append(item)
                item = ""
            elif depth >= 1:
                item += c
            i += 1
        items.append(item)
        for it in items:
            name = re.match(r"\s*([a-z_]\w*)", it)
            if name and name.group(1) != "self":
                used.add(name.group(1))
    return used


def long_fns(lines):
    """粗略地找长函数：从 fn 那一行开始数大括号，回到 0 就是函数结束。字符串里的括号会让它不准，够看大概。"""
    out = []
    for i, line in enumerate(lines):
        m = FN_RE.match(line)
        if not m:
            continue
        depth, seen, j = 0, False, i
        while j < len(lines):
            depth += lines[j].count("{") - lines[j].count("}")
            seen = seen or "{" in lines[j]
            if seen and depth <= 0:
                break
            if not seen and lines[j].rstrip().endswith(";"):
                break  # trait 里只有签名、没有函数体
            j += 1
        if seen and j - i + 1 > LONG_FN:
            out.append((m.group(4), i + 1, j - i + 1))
    return out


def main():
    repo = sys.argv[1]
    src = os.path.join(repo, "src")
    files = []
    for root, _, names in os.walk(src):
        for n in names:
            if n.endswith(".rs"):
                files.append(os.path.relpath(os.path.join(root, n), src))
    files.sort()

    rows, uses, outside, fns = [], defaultdict(set), defaultdict(set), []
    for rel in files:
        lines = open(os.path.join(src, rel), encoding="utf-8").read().splitlines()
        # 测试区从"#[cfg(test)] 下一行就是 mod 名字 {"开始；只管一行 use、一个函数的 #[cfg(test)] 不算，
        # 声明一个只给测试用的文件（#[cfg(test)] mod testing;）也不算：那个文件自己开头有 #![cfg(test)]
        cut = next((i for i, l in enumerate(lines)
                    if l.startswith(TEST_MARK) and i + 1 < len(lines)
                    and re.match(r"(pub(\([^)]*\))?\s+)?mod\s+\w+\s*\{", lines[i + 1])), len(lines))
        if TEST_FILE in (l.strip() for l in lines):
            cut = 0
        code, tests = lines[:cut], lines[cut:]
        comments = sum(1 for l in code if l.strip().startswith("//"))
        n_tests = sum(1 for l in tests if l.strip() == "#[test]")
        rows.append((rel, len(code), comments, len(tests), n_tests))
        text = "\n".join(strip_comments_and_strings(l) for l in code)
        mod = module_of(rel)
        uses[mod] |= crate_uses(text) - {mod}
        outside[mod] |= {o for o in OUTSIDE if touches(text, o)}
        fns += [(rel, *f) for f in long_fns(code)]

    print("## 文件大小（只数正式代码；测试另列）\n")
    print("| 文件 | 正式代码行 | 其中注释 | 测试行 | 测试个数 |")
    print("|---|---:|---:|---:|---:|")
    for r in sorted(rows, key=lambda r: -r[1]):
        print(f"| {r[0]} | {r[1]} | {r[2]} | {r[3]} | {r[4]} |")
    total = [sum(r[i] for r in rows) for i in (1, 2, 3, 4)]
    print(f"| **合计 {len(rows)} 个文件** | {total[0]} | {total[1]} | {total[2]} | {total[3]} |\n")

    mods = sorted(uses.keys() | {module_of(r[0]) for r in rows})
    size = defaultdict(int)
    for r in rows:
        size[module_of(r[0])] += r[1]
    used_by = defaultdict(set)
    for m in mods:
        for u in uses[m]:
            used_by[u].add(m)
    print("## 模块之间谁用谁（正式代码里的 crate:: 引用）\n")
    print("| 模块 | 正式代码行 | 它用到的模块 | 用到它的模块 | 碰到的窗口/显卡/声卡/网络/线程 |")
    print("|---|---:|---|---|---|")
    for m in sorted(mods, key=lambda m: -size[m]):
        print(f"| {m} | {size[m]} | {', '.join(sorted(uses[m])) or '—'} | "
              f"{', '.join(sorted(used_by[m])) or '—'} | {', '.join(sorted(outside[m])) or '—'} |")

    layer = read_layers(os.path.join(repo, "ARCHITECTURE.md"))
    print("\n## 对照 ARCHITECTURE.md 的分层\n")
    print("下面的层用了上面的层、模块互相引用，都应该列在结构图的\"现在的例外\"里；不在的就是新走样。\n")
    for m in sorted(mods):
        if m not in layer:
            print(f"- 分层表里没有：`{m}`（新模块要登记到结构图）")
    for m in sorted(mods):
        for u in sorted(uses[m]):
            if m in layer and u in layer and layer[u] > layer[m]:
                print(f"- 往上用：`{m}` → `{u}`")
    for m in sorted(mods):
        for u in sorted(uses[m]):
            if m < u and m in uses.get(u, set()):
                print(f"- 互相引用：`{m}` ↔ `{u}`")

    print(f"\n## 超过 {LONG_FN} 行的函数（粗略）\n")
    print("| 文件:行 | 函数 | 行数 |")
    print("|---|---|---:|")
    for rel, name, line, n in sorted(fns, key=lambda f: -f[3]):
        print(f"| {rel}:{line} | {name} | {n} |")


def read_layers(path):
    """读结构图"一、分层"那张表：从上往下一行一层，第二列里反引号括着的是模块名。
    返回 模块 → 层号，越往上的层号越大；"下面的不用上面的"就是被用的层号不能比自己大。"""
    rows, inside = [], False
    for line in open(path, encoding="utf-8"):
        if line.startswith("## "):
            inside = line.startswith("## 一、分层")
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if inside and line.startswith("|") and len(cells) >= 2 and "`" in cells[1]:
            rows.append(re.findall(r"`([a-z_]+)/?`", cells[1]))
    return {m: len(rows) - i for i, mods in enumerate(rows) for m in mods}


if __name__ == "__main__":
    main()
