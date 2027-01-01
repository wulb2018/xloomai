use std.json
use std.project
use std.text

// 待检查的是本批最后一次实际写入。切换项目或修改源码后不可套用旧诊断。
record SourceCheck {
    app: String
    digest: String
    index: I64
    id: String
}

record ChangeHint {
    code: String
    edit: project.Fix
    order: I64
    key: String
}

record RevisionCheck {
    files: Map[String, String]
    seen: Map[String, Bool]
    changed: I64
    preview: Map[String, String]
}

// 与 x check --fix 一样，只改项目内的源码，不猜名字。按行列从后往前改，
// 每轮跳过重叠的区间，下一轮必须用更新后的源码重新检查。
fn fix_sources(
    before: RevisionCheck,
    problems: List[project.Problem],
) -> RevisionCheck {
    var grouped: Map[String, List[ChangeHint]] = Map.new()
    for problem in problems {
        const path = problem.file
        if not path.ends_with(
            ".x",
        ) or not source_path(
            path,
        ) or not before.files.get(path).is_some() or problem.hint.unwrap_or("").starts_with(
            "did you mean",
        ) {
            continue
        }
        const edit = problem.fix else {
            continue
        }
        const line: I64 = widen(edit.line)
        const col: I64 = widen(edit.col)
        if line < 1 or col < 1 or line > 2147483647 {
            continue
        }
        const key = json.encode([path, problem.code, "\{line}", "\{col}", edit.replace])
        if before.seen.get(key).is_some() {
            continue
        }
        var hints = grouped.get(path).unwrap_or([])
        hints.push(ChangeHint {
            code: problem.code,
            edit: edit,
            order: (line * 4294967296) + col,
            key: key,
        })
        grouped.insert(key: path, value: hints)
    }
    var next = before
    for path in grouped.keys() {
        const original = before.files.get(path).unwrap_or("")
        var bom = ""
        var body = original
        if body.starts_with("\u{feff}") {
            set bom = "\u{feff}"
            set body = text.slice(s: body, start: 1, end: body.len())
        }
        var lines = body.split("\n")
        var previous = 0
        var edge = 0
        const hints = grouped.get(path).unwrap_or([])
        for hint in hints.sorted_by(|item| item.order).reversed() {
            const edit = hint.edit
            const line: I64 = widen(edit.line)
            const column: I64 = widen(edit.col)
            const start = column - 1
            const span: I64 = widen(edit.len)
            const end = start + span
            if line > lines.len() or (line == previous and end >= edge) {
                continue
            }
            const chars = lines[line - 1].chars()
            if end > chars.len() {
                continue
            }
            const left = text.from_chars(chars.take(start))
            const right = text.from_chars(chars.skip(end))
            const updated = "\{left}\{edit.replace}\{right}"
            if updated == lines[line - 1] {
                continue
            }
            set lines[line - 1] = updated
            set previous = line
            set edge = start
            next.seen.insert(key: hint.key, value: true)
            set next.changed = next.changed + 1
            const key = "\{path}:\{line}"
            if next.preview.len() < 20 or next.preview.get(key).is_some() {
                const snippet = clipped(s: updated.trim(), limit: 180)
                next.preview.insert(key: key, value: "\{hint.code} \{snippet}")
            }
        }
        const result = text.join(parts: lines, sep: "\n")
        next.files.insert(key: path, value: "\{bom}\{result}")
    }
    return next
}

fn checked_message(problems: List[project.Problem], staged: RevisionCheck) -> String {
    var lines: List[String] = []
    if problems.is_empty() {
        lines.push("检查通过，没有错误。")
    } else {
        if project.has_errors(problems) {
            lines.push("检查没有通过。")
        } else {
            lines.push("检查通过，有警告。")
        }
        lines.push(json.encode(problems))
    }
    if staged.changed > 0 {
        lines.push("已应用 \{staged.changed} 处编译器修正，请按新源码继续。以下最多列出 20 行。")
        for key in staged.preview.keys().sorted() {
            const value = staged.preview.get(key).unwrap_or("")
            lines.push("\{key} \{value}")
        }
    }
    return text.join(parts: lines, sep: "\n")
}
