// 装插件、拆插件（types.md 8.8）：应用给插件一个登记的地方，插件自己来登记。
use std.upgrade

/// 插件来登记自己会做什么。
pub interface Menu @1 {
    /// 加一项。插件拆出时自动去掉。
    act add(title: String)
}

/// 应用。
strand App @1 {
    /// 登记的地方。
    give menu: Menu@1

    var titles: List[String] = []

    weave {
        provide menu = self
    }

    act add(title: String) {
        forward {
            titles.push(copy(title))
        }
        backward {
            for i in 0..titles.len() {
                if titles[i] == title {
                    titles.remove(i)
                    return
                }
            }
        }
    }

    /// 现在有哪些项。
    tool items() -> List[String] {
        return titles
    }

    /// 装上一个插件。返回成功时它已经在运行。
    /// path: 镜像，相对于宿主放行的目录
    tool install(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            insert path
        }?
        log("装好了：\{path}")
        return ok(())
    }

    /// 拆掉一个插件。返回结果的说明。
    /// name: 线的全名，例如 hello.Hello
    tool uninstall(name: String) -> String uses reweave {
        const r = reweave {
            retire name
        }
        return match r {
            ok(_) => "拆掉了"
            err(conflict(reason)) => "现在拆不了：\{reason}"
            err(e) => "没有拆掉：\{e}"
        }
    }

    /// 换成新版本：同一个块里拆掉旧的，插入同名的新镜像。
    /// name: 线的全名
    /// path: 新镜像
    tool update(name: String, path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            retire name
            insert path
        }
    }

    /// 装过哪些插件，先装的在前。
    tool installed() -> List[String] {
        return upgrade.inserted()
    }
}

/// 一个插件。实际用的时候放在另一个包里，单独编译。
strand Hello @1 {
    need menu: Menu@1

    weave {
        do menu.add("打招呼")
    }

    /// 打招呼。
    /// name: 名字
    tool hello(name: String len 1..=40) -> String {
        return "你好，\{name}"
    }
}
