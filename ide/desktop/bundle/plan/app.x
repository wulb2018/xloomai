use std.json
use std.release

record Method {
    name: String
    signature: String
    preview: Bool
    effects: List[String]
}

record Schema {
    version: I64
    tools: List[Method]
}

/// CLI 成品只含当前目标的引导、应用镜像及其工具说明。构建时不激活应用。
strand Builder @1 {
    /// 绑定本机模板、入口约定和完整成品顺序。
    /// windows: 是否生成 Windows x64 成品
    /// schema: 本次已读取的工具说明
    /// members: 本次写入的各段长度与校验值
    tool seal(
        windows: Bool,
        schema: String,
        members: List[release.Member],
    ) -> Result[String, String] {
        const template = match windows {
            true => "x-launch.exe"
            false => "x-launch"
        }
        if members.len() != 3 or members[1].path != "app.xs" or members[1].size <= 0 or members[2] != release.member(
            path: "app.tools.json",
            data: schema.bytes(),
        ) {
            return err("应用镜像与工具说明不完整。")
        }
        const raw = json.parse(schema) else {
            return err("应用工具说明不是 JSON。")
        }
        const info = json.get[Schema](value: raw, path: "$") else {
            return err("无法读取应用工具说明。")
        }
        if json.get[String](
            value: raw,
            path: "$.strand",
        ).unwrap_or("").trim().is_empty() or info.version <= 0 {
            return err("未声明有效应用线和版本。")
        }
        var found = false
        for item in info.tools {
            if item.name == "main" {
                if found or item.preview or not item.effects.is_empty() or item.signature != "(args: List[String]) -> String" {
                    return err("需要唯一的无效应入口 main(args: List[String]) -> String。")
                }
                set found = true
            }
        }
        if not found {
            return err("应用没有 main 工具。")
        }
        return release.trailer(template: template, members: members)
    }
}
