// Result、?、else、match 与类型转换。

/// 读取配置时可能出现的错误。
pub choice ReadErr {
    not_found(path: String)
    no_permission
}

/// 配置。
pub record Config {
    name: String len 1..=64
    level: U8 in 0..=10
}

/// 用户编号，不能和普通整数混用。
pub distinct UserId = U64

/// 一个图形。
choice Shape {
    circle(radius: F64)
    rect(w: F64, h: F64)
    empty
}

fn load_config(path: String) -> Result[Config, ReadErr | ParseErr] {
    const text = read_file(path)?
    const config = parse(text)?
    return ok(config)
}

fn first_name(names: List[String]) -> Result[String, Empty] {
    const first = names.get(0) else {
        return err(Empty)
    }
    return ok(first)
}

fn start_up(path: String) -> Result[Config, ReadErr | ParseErr] {
    const config = load_config(path) ? "启动时读取配置"
    log("配置 \{config.name} 已读取")
    return ok(config)
}

fn handle(path: String) {
    match load_config(path) {
        ok(config) => start(config)
        err(not_found(p)) => create_default(path: p)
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
    const parsed = parse_int(text: "42") else |e| {
        return err(e)
    }
    return ok(back)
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
