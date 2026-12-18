// 接口、act 的 forward / backward，以及线的字段。
// 别的包要用这里的声明，必须写了 pub。

/// 8 位灰度像素。
pub record Gray8 {
    pixels: List[U8]
}

/// 全黑的画面。
/// len: 像素个数
pub fn Gray8.blank(len: U32) -> Gray8 {
    return Gray8 { pixels: [] }
}

/// 像素个数。
/// g: 画面
pub fn (g: Gray8) count() -> U32 {
    return g.pixels.len()
}

/// 画布的修订号，每次写入都会加一。
pub distinct Rev = U64

/// 某个修订号下的内容。
pub record Snapshot[T] {
    value: T
    rev: Rev
}

/// 写入时发现画布已经被别人改过。
pub choice Conflict {
    stale(current: Rev)
}

/// 画布上的一个图层。
pub record Layer {
    name: String
}

/// 登记表里的编号。
pub distinct Id = U64

/// 一个处理器。
pub record Handler {
    name: String
}

/// 一块 8 位灰度画布。
pub interface Canvas @1 {
    fn len() -> U32
    fn read() -> Snapshot[Gray8]
    act add_layer(name: String) -> Layer commutes
    fn write_if(rev: Rev, pixels: Gray8) -> Result[Rev, Conflict] uses fire
}

/// 一个按名字登记处理器的表。
pub interface Registry @1 {
    act add(name: String, handler: Handler) -> Id commutes
    act set_title(title: String)
}

/// 放在内存里的画布。
strand MemCanvas @1 {
    /// 画布服务。
    give canvas: Canvas@1

    var layers: List[Layer] = []
    var pixels: Gray8 = Gray8.blank(len: 256)
    const max_layers: U32 = 64

    weave {
        provide canvas = self
    }

    fn len() -> U32 {
        return pixels.count()
    }

    act add_layer(name: String) -> Layer commutes {
        forward {
            return layers.push(name: name)
        }
        backward(layer) {
            layers.remove(layer: layer)
        }
    }
}
