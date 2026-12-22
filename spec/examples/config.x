// 用 std.json 读配置：直接解码成自己的类型，范围一起检查（spec/std.md 第 9 节）。

use std.json

/// 日志的详细程度。
pub choice Level {
    quiet
    normal
    /// 写到文件里。
    file(path: String len 1..=255)
}

/// 服务的配置。
pub record Config {
    host: String len 1..=255
    port: U16 in 1..=65535
    level: Level
    /// 每个用户的限额。
    quota: Map[String, U32]
    note: Option[String]
}

/// 读配置。出错时说明是哪一处、应该是什么。
/// text: 配置文件的内容
pub fn load(text: String) -> Result[Config, String] {
    return match json.decode[Config](text) {
        ok(c) => ok(c)
        err(missing(path)) => err("缺少 \{path}")
        err(out_of_range(path, want)) => err("\{path} 应该在 \{want} 之间")
        err(e) => err("配置写错了：\{e}")
    }
}

/// 只看端口，不关心别的内容。
/// text: 配置文件的内容
pub fn port_of(text: String) -> Result[I64, json.JsonErr] {
    const v = json.parse(text)?
    return json.get(value: v, path: "$.port")
}

/// 写回去。
/// c: 配置
pub fn save(c: Config) -> String {
    return json.pretty(c)
}
