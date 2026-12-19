// 接口、act 的 forward / backward，以及线的字段。
// 别的包要用这里的声明，必须写了 pub。

/// 8 位灰度像素。
pub record Gray8 {
    pixels: List[U8]
}

/// 全黑的画面。
/// len: 像素个数
pub fn Gray8.blank(len: I64) -> Gray8 {
    var pixels: List[U8] = []
    for i in 0..len {
        pixels.push(item: 0)
    }
    return Gray8 { pixels: pixels }
}

/// 像素个数。
/// g: 画面
pub fn (g: Gray8) count() -> I64 {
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
    fn len() -> I64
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
    var image: Gray8 = Gray8.blank(len: 256)
    var revision: Rev = Rev(0)
    const max_layers: I64 = 64

    weave {
        provide canvas = self
    }

    fn len() -> I64 {
        return image.count()
    }

    fn read() -> Snapshot[Gray8] {
        return Snapshot { value: image, rev: revision }
    }

    /// 只有画布还停在修订号 rev 时才写入；写入后修订号加一。
    /// 存进线里的值要先 copy：参数在这次调用结束后就会被回收。
    fn write_if(rev: Rev, pixels: Gray8) -> Result[Rev, Conflict] uses fire {
        if rev != revision {
            return err(Conflict.stale(current: revision))
        }
        set image = copy(pixels)
        set revision = Rev(revision.value + 1)
        return ok(revision)
    }

    act add_layer(name: String) -> Layer commutes {
        forward {
            if layers.len() >= max_layers {
                fail("图层已满")
            }
            const layer = Layer { name: name }
            layers.push(item: copy(layer))
            return layer
        }
        backward(layer) {
            set layers = copy(layers.filter(|l| l != layer))
        }
    }
}
