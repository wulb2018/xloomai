// 主控线和干活的线。主控线一直开着，换的是干活的线（types.md 8.7）。
// 源码由宿主提供的 `project.Project` 读写，只能动宿主指定的项目目录（project.md）。
use std.project

/// 应用的功能。
interface Work @1 {
    /// 回答一句话。
    /// text: 收到的话
    fn reply(text: String) -> String
}

/// 干活的线：应用的功能都写在这里。
strand Worker @1 {
    /// 应用的功能。
    give work: Work@1

    weave {
        provide work = self
    }

    fn reply(text: String) -> String {
        return "收到：\{text}"
    }
}

/// 主控线：改源码，换上新版本。
strand Main @1 {
    need app: project.Project@1
    need work: Work@1 optional

    /// 项目里有哪些文件。
    tool files() -> Result[List[project.Entry], project.ProjectErr] {
        return app.list()
    }

    /// 改一个已有的文件。测试没有通过就改回去；通过了就编译，换上新版本。返回结果的说明。
    /// path: 文件，例如 `main.x`
    /// text: 新的全文
    tool update(
        path: String,
        text: String,
    ) -> Result[String, project.ProjectErr] uses fire, reweave {
        const old = app.read(path)?
        fire app.write([project.Change.edit(path: path, old: old, text: text)])?
            compensate none
        const tested = app.run_tests()?
        if not tested.is_ok() {
            const now = app.read(path)?
            fire app.write([project.Change.edit(path: path, old: now, text: old.text)])?
                compensate none
            return ok("没有通过，已经改回去：\n\{explain(tested)}")
        }
        const built = app.build()?
        const image = built.image("self_update.Worker") else {
            return ok("没有编译出干活的线")
        }
        const r = reweave {
            replace work with image
        }
        return ok(match r {
            ok(_) => "换好了"
            err(why) => "源码已经改好，但没有换上：\{why}"
        })
    }
}

/// 把没通过的地方写成一段文字，可以直接发给模型。
fn explain(t: project.Tested) -> String {
    var out = ""
    for p in t.problems {
        set out = "\{out}\{p.text()}\n"
    }
    for f in t.failures {
        set out = "\{out}\{f.file}:\{f.line}: \{f.name}\n\{f.text}\n"
    }
    return out
}
