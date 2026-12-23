// 一种接口，几根线（types.md 9.6）：每个插件提供一种导出格式，应用挨个调用。
use std.text

/// 一种导出格式。
pub interface Format @1 {
    /// 名字，例如 csv。
    fn name() -> String

    /// 把几行内容变成一份文件的文字。
    fn render(rows: List[String]) -> Result[String, String]
}

/// 应用。装了几种格式就能导出几种，一种都没装也照常运行。
strand Exporter @1 {
    need formats: Format@1 many

    /// 现在能导出哪些格式，先装的在前。
    tool names() -> List[String] {
        var out: List[String] = []
        for f in formats {
            out.push(f.name())
        }
        return out
    }

    /// 导出成一种格式。
    /// format: 格式的名字
    /// rows: 每一行
    tool export(format: String, rows: List[String]) -> Result[String, String] {
        for f in formats {
            if f.name() == format {
                return f.render(rows)
            }
        }
        return err("没有 \{format} 这种格式")
    }
}

/// 一个插件。实际用的时候每个插件在自己的包里，单独编译。
strand Lines @1 {
    /// 是几种格式里的一种：别的插件也可以叫 format。
    give format: Format@1 many

    weave {
        provide format = self
    }

    fn name() -> String {
        return "lines"
    }

    fn render(rows: List[String]) -> Result[String, String] {
        return ok(text.join(parts: rows, sep: "\n"))
    }
}

/// 另一个插件。
strand Quoted @1 {
    /// 是几种格式里的一种。
    give format: Format@1 many

    weave {
        provide format = self
    }

    fn name() -> String {
        return "quoted"
    }

    fn render(rows: List[String]) -> Result[String, String] {
        if rows.is_empty() {
            return err("没有内容")
        }
        return ok(text.join(parts: rows.map(|r| "> \{r}"), sep: "\n"))
    }
}
