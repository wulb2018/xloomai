// Result、?、else、match 与类型转换。
use std.text

/// 读取配置时可能出现的错误。
pub choice ReadErr {
    not_found(path: String)
    no_permission
}

/// 解析配置时可能出现的错误。
pub choice ParseErr {
    bad_line(line: U32)
}

/// 配置。
pub record Config {
    name: String len 1..=64
    level: U8 in 0..=10
}

/// 用户编号，不能和普通整数混用。
pub distinct UserId = U64

/// 名单为空。
choice NameErr {
    empty
}

/// 一个图形。
choice Shape {
    circle(radius: F64)
    rect(w: F64, h: F64)
    empty
}

/// 代替真的读文件；真的要用 `std.fs`，见 fs.md。
fn read_file(path: String) -> Result[String, ReadErr] {
    if path.is_empty() {
        return err(ReadErr.not_found(path: path))
    }
    return ok("平静")
}

fn load_config(path: String) -> Result[Config, ReadErr | ParseErr] {
    const content = read_file(path)?
    const config = parse(content)?
    return ok(config)
}

fn parse(content: String) -> Result[Config, ParseErr] {
    if content == "" {
        return err(ParseErr.bad_line(line: 1))
    }
    return ok(Config { name: content, level: 0 })
}

fn first_name(names: List[String]) -> Result[String, NameErr] {
    const first = names.get(0) else {
        return err(NameErr.empty)
    }
    return ok(first)
}

fn start_up(path: String) -> Result[Config, ReadErr | ParseErr] {
    const config = load_config(path) ? "启动时读取配置"
    log("配置 \{config.name} 已读取")
    return ok(config)
}

fn start(config: Config) {
    log("以 \{config.name} 启动")
}

fn create_default(path: String) {
    log("在 \{path} 创建默认配置")
}

fn handle(path: String) {
    match load_config(path) {
        ok(config) => start(config)
        err(not_found(p)) => create_default(path: p)
        err(bad_line(n)) => log("配置第 \{n} 行有误")
        err(no_permission) => {
            fail("配置文件没有读权限")
        }
    }
}

fn area(shape: Shape) -> F64 {
    return match shape {
        circle(radius) => 3.14159 * (radius * radius)
        rect(w, h) => w * h
        empty => 0.0
    }
}

fn convert(x: F64) -> Result[U8, RangeErr] {
    const small: U8 = 200
    const big: I64 = widen(small)
    const back: U8 = narrow[U8](big)?
    const n: I64 = round(x: x)?
    log("\{big} 取整得到 \{n}")
    return ok(back)
}

fn level_of(s: String) -> I64 {
    const parsed = text.parse_int(s) else |e| {
        log("\{s} 不是整数：\{e}")
        return 0
    }
    return parsed
}

/// 返回列表里最大的元素。
/// items: 要比较的元素
pub fn largest[T: Order](items: List[T]) -> Option[T] {
    const first = items.get(0) else {
        return none
    }
    var best = first
    for item in items {
        if item > best {
            set best = item
        }
    }
    return some(best)
}
