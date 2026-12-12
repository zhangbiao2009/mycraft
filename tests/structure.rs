//! 结构图（ARCHITECTURE.md 五"谁不能用谁"）里能自动查的两件事：
//! 规则和界面模块不往上用（第 3 条），文件不越写越长。
//!
//! 读 src/ 下的源文件，只看正式代码：第一个"`#[cfg(test)]` 下一行就是 `mod 名字 {`"之前的部分，
//! 整个文件只给测试用的（开头写着 `#![cfg(test)]`）不算。切法和
//! `.claude/skills/structure-review/measure.py` 一样，两边数出来的行数对得上。
//!
//! 例外列表就是结构图里的"现在的例外"：理顺一条，两边各删一条。列表里的例外不再出现时这里也会失败，
//! 提醒把它删掉；文件上限也一样，文件短了就要把上限调低。所以两张表只会变短，不会悄悄变长。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// 它们不能用的上层模块：接线、联机、画面、声音。
const UPPER: &[&str] = &["app", "launch", "net", "renderer", "sound"];
/// 它们也不能碰的外部库：显卡（wgpu）、声卡（cpal）。
const OUTSIDE: &[&str] = &["wgpu", "cpal"];
/// 现在的例外：(模块, 它用了谁)。和 ARCHITECTURE.md 五"现在的例外"是同一张表。
const ALLOWED: &[(&str, &str)] = &[("goal", "renderer"), ("menu", "renderer")];

/// 一个文件的正式代码最多多少行（空行、注释都算，和 measure.py 的"代码"一栏一样）。
const MAX_LINES: usize = 800;
/// 已经超过的文件各自的上限：结构整理第 2 批做完时的行数，往上取整到 50。
const CAPS: &[(&str, usize)] = &[("net/mod.rs", 1150)];
/// 有上限的文件短了这么多，就该把上限调低。
const SHRINK: usize = 50;

#[test]
fn rule_and_interface_modules_stay_off_the_upper_layers() {
    let mut seen = BTreeSet::new();
    let mut wrong = Vec::new();
    let checked = checked_modules();
    for (rel, code) in sources() {
        let module = top_module(&rel);
        if !checked.contains(module) {
            continue;
        }
        let text = code
            .iter()
            .map(|line| strip_comments_and_strings(line))
            .collect::<Vec<_>>()
            .join("\n");
        let used = crate_uses(&text);
        let outside = OUTSIDE
            .iter()
            .filter(|lib| text.contains(&format!("{lib}::")));
        for name in UPPER.iter().filter(|m| used.contains(**m)).chain(outside) {
            match ALLOWED
                .iter()
                .find(|&&(m, used)| m == module && used == *name)
            {
                Some(&pair) => {
                    seen.insert(pair);
                }
                None => wrong.push(format!("{rel}: {module} → {name}")),
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "rule and interface modules use upper layers (ARCHITECTURE.md 五, rule 3):\n{}",
        wrong.join("\n")
    );
    let gone: Vec<_> = ALLOWED
        .iter()
        .filter(|pair| !seen.contains(*pair))
        .collect();
    assert!(
        gone.is_empty(),
        "these exceptions are gone: remove them from ALLOWED and from ARCHITECTURE.md 五 \"现在的例外\": {gone:?}"
    );
}

#[test]
fn files_stay_under_their_size_cap() {
    let sources = sources();
    let mut wrong = Vec::new();
    for (rel, code) in &sources {
        let cap = CAPS
            .iter()
            .find(|(file, _)| file == rel)
            .map_or(MAX_LINES, |&(_, cap)| cap);
        if code.len() > cap {
            wrong.push(format!(
                "{rel}: {} lines of code, the cap is {cap}: split it (ARCHITECTURE.md 四)",
                code.len()
            ));
        } else if cap > MAX_LINES && code.len() < cap - SHRINK {
            wrong.push(format!(
                "{rel}: {} lines of code, well under its cap {cap}: lower the cap in CAPS",
                code.len()
            ));
        }
    }
    for (file, _) in CAPS {
        if !sources.iter().any(|(rel, _)| rel == file) {
            wrong.push(format!("{file} is in CAPS but no longer exists: remove it"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 每个顶层模块都在分层表里有一行。不在表里的模块不知道是哪一层，上面那条规则就查不到它：
/// 新写的规则模块忘了写进表里，它往上用也没人管。
#[test]
fn every_module_has_a_layer() {
    let layered: BTreeSet<String> = layer_rows()
        .into_iter()
        .flat_map(|(_, modules)| modules)
        .collect();
    let sources = sources();
    let missing: BTreeSet<&str> = sources
        .iter()
        .map(|(rel, _)| top_module(rel))
        .filter(|module| !layered.contains(*module))
        .collect();
    assert!(
        missing.is_empty(),
        "these modules are in no row of the table in ARCHITECTURE.md \"一、分层\": add each to its layer: {missing:?}"
    );
}

/// src/ 下每个 .rs 文件：(相对路径，用 `/` 分隔；正式代码的每一行)。
fn sources() -> Vec<(String, Vec<String>)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&src, &mut files);
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let rel = path.strip_prefix(&src).unwrap().to_string_lossy();
            let text = fs::read_to_string(&path).unwrap();
            let lines: Vec<String> = text.lines().map(str::to_owned).collect();
            (rel.replace('\\', "/"), code_lines(lines))
        })
        .collect()
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

/// 正式代码：测试区之前的行。测试区从"`#[cfg(test)]` 下一行就是 `mod 名字 {`"开始；
/// 只管一行 `use`、一个函数的 `#[cfg(test)]` 不算，声明测试用的文件（`#[cfg(test)] mod testing;`）也不算。
fn code_lines(mut lines: Vec<String>) -> Vec<String> {
    if lines.iter().any(|line| line.trim() == "#![cfg(test)]") {
        return Vec::new();
    }
    let cut = (0..lines.len())
        .find(|&i| {
            lines[i].starts_with("#[cfg(test)]")
                && lines.get(i + 1).is_some_and(|next| opens_module(next))
        })
        .unwrap_or(lines.len());
    lines.truncate(cut);
    lines
}

/// 这一行是不是 `mod 名字 {`（前面可以有 `pub`、`pub(super)` 这些；和 measure.py 一样，从行首开始）。
fn opens_module(line: &str) -> bool {
    let mut rest = line;
    if let Some(after) = rest.strip_prefix("pub") {
        rest = after.trim_start();
        if rest.starts_with('(') {
            let Some(close) = rest.find(')') else {
                return false;
            };
            rest = rest[close + 1..].trim_start();
        }
    }
    let Some(after) = rest.strip_prefix("mod ") else {
        return false;
    };
    let after = after.trim_start();
    let name_end = after
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(after.len());
    name_end > 0 && after[name_end..].trim_start().starts_with('{')
}

/// ARCHITECTURE.md"一、分层"那张表：每一行是（层的名字，这一层的模块）。第二列里反引号括着的是模块名，
/// `mobs/` 这样带 `/` 的是一个目录，名字里去掉 `/`。
fn layer_rows() -> Vec<(String, Vec<String>)> {
    let map =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("ARCHITECTURE.md")).unwrap();
    let mut inside = false;
    let mut rows = Vec::new();
    for line in map.lines() {
        if line.starts_with("## ") {
            inside = line.starts_with("## 一、分层");
            continue;
        }
        let cells: Vec<&str> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if inside && line.starts_with('|') && cells.len() >= 2 && cells[1].contains('`') {
            let names = cells[1].split('`').skip(1).step_by(2);
            let names = names.map(|name| name.trim_end_matches('/').to_owned());
            rows.push((cells[0].to_owned(), names.collect()));
        }
    }
    rows
}

/// 规则模块和界面模块：分层表里层的名字写着"纯逻辑"的那两行（界面、规则）。
/// 从表里读、不在这里另抄一份：表里加了新的规则模块，这里自动跟着查。
/// 一定要正好两行：哪一行的名字改了、"纯逻辑"没了，那一行的模块就悄悄不查了。
fn checked_modules() -> BTreeSet<String> {
    let rows: Vec<_> = layer_rows()
        .into_iter()
        .filter(|(layer, _)| layer.contains("纯逻辑"))
        .collect();
    assert_eq!(
        rows.len(),
        2,
        "expected the two 纯逻辑 rows (界面, 规则) in the table of ARCHITECTURE.md \"一、分层\", found {rows:?}"
    );
    rows.into_iter().flat_map(|(_, modules)| modules).collect()
}

/// `src/` 下的相对路径属于哪个顶层模块：`player.rs` → `player`，`mobs/kind.rs` → `mobs`。
fn top_module(rel: &str) -> &str {
    let first = rel.split('/').next().unwrap_or(rel);
    first.strip_suffix(".rs").unwrap_or(first)
}

/// 去掉字符串和 `//` 注释再找引用：注释里讲"wgpu 的深度范围"不等于真的用了 wgpu。
fn strip_comments_and_strings(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push_str("\"\"");
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                        }
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => break,
            _ => out.push(c),
        }
    }
    out
}

/// 正式代码里用到的 `crate::` 顶层模块：`crate::a::…`、`crate::a;`，
/// 也包括成组的 `use crate::{a, b::c}`（可能跨行、可能嵌套大括号）。
fn crate_uses(text: &str) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    for (at, _) in text.match_indices("crate::") {
        let rest = &text[at + "crate::".len()..];
        if let Some(group) = rest.strip_prefix('{') {
            let mut depth = 1;
            let mut item = String::new();
            for c in group.chars() {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                if depth == 0 || (depth == 1 && c == ',') {
                    used.extend(first_name(&item));
                    item.clear();
                    if depth == 0 {
                        break;
                    }
                } else {
                    item.push(c);
                }
            }
        } else {
            used.extend(first_name(rest));
        }
    }
    used.remove("self");
    used
}

/// 一段路径开头的名字（`renderer::Line` → `renderer`）。
fn first_name(path: &str) -> Option<String> {
    let path = path.trim_start();
    let end = path
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(path.len());
    (end > 0).then(|| path[..end].to_owned())
}
