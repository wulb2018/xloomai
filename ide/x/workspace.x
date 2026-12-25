use std.project
use std.json

// 只保存一轮。对比新旧内容以后还要带上读取时的 rev，避免踩掉并发改动。
record History {
    before: Code
    written: Code
}

record ToolInfo {
    name: String
    signature: String
    preview: Bool
}

record Catalog {
    tools: List[ToolInfo]
}

fn accepts_input(schema: String) -> Bool {
    const catalog = json.decode[Catalog](schema) else {
        return false
    }
    for entry in catalog.tools {
        if entry.name == "reply" and not entry.preview and entry.signature == "(input: String) -> String" {
            return true
        }
    }
    return false
}

record Snapshot {
    main: project.Source
    checks: project.Source
    history: project.Source
}

fn (s: Snapshot) code() -> Code {
    return Code { source: s.main.text, tests: s.checks.text }
}

fn (s: Snapshot) changes(next: Code, history: String) -> List[project.Change] {
    return [
        project.Change.edit(path: "main.x", old: s.main, text: next.source),
        project.Change.edit(path: "main_test.x", old: s.checks, text: next.tests),
        project.Change.edit(path: "history.json", old: s.history, text: history),
    ]
}

fn (s: Snapshot) restore() -> Result[List[project.Change], String] {
    const old = json.decode[History](s.history.text) else {
        return err("没有可以撤回的版本。")
    }
    if old.written != s.code() {
        return err("源码在 IDE 外改动过，已取消撤回。")
    }
    return ok(s.changes(next: old.before, history: "null"))
}

fn manifest() -> String {
    return "pack work @0.1.0\n"
}

fn empty_project() -> List[project.Change] {
    return [
        project.Change.create(path: "x.pack", text: manifest()),
        project.Change.create(path: "main.x", text: ""),
        project.Change.create(path: "main_test.x", text: ""),
        project.Change.create(path: "history.json", text: "null"),
    ]
}

fn diagnostic(t: project.Tested) -> String {
    var report = ""
    for p in t.problems {
        if not p.warning {
            set report = "\{report}\{p.text()}\n"
        }
    }
    for f in t.failures {
        set report = "\{report}\{f.file}:\{f.line}  \{f.name}\n\{f.text}\n"
    }
    return report
}

fn example() -> Code {
    const source =
        \\/// 随手记。
        \\strand App @1 {
        \\    keep notes: List[String] = []
        \\
        \\    /// 输入一条笔记，或输入“查看”。
        \\    /// input: 笔记或指令
        \\    tool reply(input: String) -> String {
        \\        if input != "查看" {
        \\            notes.push(copy(input))
        \\        }
        \\        var output = ""
        \\        for i in 0..notes.len() {
        \\            set output = "\{output}\{i + 1}. \{notes[i]}\n"
        \\        }
        \\        return output
        \\    }
        \\}
    return Code { source: "\{source}\n", tests: "" }
}
