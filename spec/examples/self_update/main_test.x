// 测试里用假的项目，不碰真的文件（project.md 第 6 节）。
use std.project

/// 只有一个文件的项目。文件里有 `坏` 字时，测试不通过。
strand FakeProject @1 {
    /// 假的项目。
    give app: project.Project@1
    var text: String = "旧的"

    weave {
        provide app = self
    }

    fn list() -> Result[List[project.Entry], project.ProjectErr] {
        return ok([project.Entry { path: "main.x", size: 6, rev: text }])
    }

    fn read(path: String) -> Result[project.Source, project.ProjectErr] {
        if path != "main.x" {
            return err(project.ProjectErr.missing(path: path))
        }
        return ok(project.Source { text: text, rev: text })
    }

    fn write(changes: List[project.Change]) -> Result[Unit, project.ProjectErr] uses fire {
        for c in changes {
            if c.base != some(text) {
                return err(project.ProjectErr.stale(path: c.path))
            }
            const t = c.text else {
                return err(project.ProjectErr.failed(reason: "假的项目不能删文件"))
            }
            set text = copy(t)
        }
        return ok(())
    }

    fn check() -> Result[List[project.Problem], project.ProjectErr] {
        return ok([])
    }

    fn run_tests() -> Result[project.Tested, project.ProjectErr] {
        if text.contains("坏") {
            const f = project.Failure {
                name: "能回答",
                file: "main_test.x",
                line: 3,
                text: "expect 不成立",
            }
            return ok(project.Tested { problems: [], passed: 0, failures: [f] })
        }
        return ok(project.Tested { problems: [], passed: 1, failures: [] })
    }

    fn build() -> Result[project.Built, project.ProjectErr] {
        return ok(
            project.Built {
                problems: [],
                images: [
                    project.Image { name: "self_update.Worker", path: "v2/self_update.Worker.xs" },
                ],
            },
        )
    }
}

test "没通过就改回去" {
    weave FakeProject
    const m = weave Main
    const r = fire m.update(path: "main.x", text: "坏的")
        compensate none
    expect r == ok("没有通过，已经改回去：\nmain_test.x:3: 能回答\nexpect 不成立\n")
    expect m.files() == ok([project.Entry { path: "main.x", size: 6, rev: "旧的" }])
}

test "没有这个文件" {
    weave FakeProject
    const m = weave Main
    const r = fire m.update(path: "other.x", text: "x")
        compensate none
    expect r == err(project.ProjectErr.missing(path: "other.x"))
}

// 测试宿主不放行换线，源码仍然改好了。
test "通过了就去换线" {
    weave FakeProject
    const m = weave Main
    const r = fire m.update(path: "main.x", text: "新的")
        compensate none
    expect r == ok("源码已经改好，但没有换上：denied")
    expect m.files() == ok([project.Entry { path: "main.x", size: 6, rev: "新的" }])
}
