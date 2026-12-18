// 接口、act 的 forward / backward，以及线的字段。

/// 一块 8 位灰度画布。
interface Canvas @1 {
    fn len() -> U32
    fn read() -> Snapshot[Gray8]
    act add_layer(name: String) -> Layer commutes
    fn write_if(rev: Rev, pixels: Gray8) -> Result[Rev, Conflict] uses fire
}

/// 一个按名字登记处理器的表。
interface Registry @1 {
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
        return pixels.len()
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
