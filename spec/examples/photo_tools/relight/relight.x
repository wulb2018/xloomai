// 给画布提亮的线：草稿 / 许可 / 提交，依赖的织入与拆出。
// 模块 photo_tools.relight：画布接口来自依赖包 acme_canvas，其余接口来自本包的根模块 photo_tools。
use acme_canvas
use photo_tools

/// 给画布提亮。
///
/// 模型先看预览，经许可才写回。
strand Relight @2 {
    need canvas: acme_canvas.Canvas@1
    need audit: photo_tools.Audit@1 optional
    need metrics: photo_tools.Metrics@1 optional

    /// 当前的提亮档位。
    give relight: photo_tools.Brightener@1

    keep current: U8 = 0

    weave {
        do canvas.add_layer(name: "relight")
        provide relight = self
    }

    during audit {
        do audit.note(text: "Relight v2 已织入") undo audit.note(text: "Relight v2 已拆出")
        during metrics {
            do metrics.track(name: "relight")
        }
    }

    fn level() -> U8 {
        return current
    }

    /// 整体提亮。越亮的像素增加得越少，不会过曝。
    /// by: 提亮多少级
    tool brighten(by: U8 in 1..=128) -> Preview[acme_canvas.Snapshot[acme_canvas.Gray8]] uses fire {
        draft {
            const src = canvas.read()
            const pixels = src.value.pixels.map(|p| lift(p: p, by: by))
            return acme_canvas.Snapshot {
                value: acme_canvas.Gray8 { pixels: pixels },
                rev: src.rev,
            }
        }
        apply(result) {
            fire canvas.write_if(rev: result.rev, pixels: result.value)?
                compensate none
            set current = by
        }
    }
}

/// 把一个像素提亮 by 级：p + (255 - p) * by / 255。
/// 先放宽到 U16 计算，免得中间结果溢出。
fn lift(p: U8, by: U8) -> U8 {
    const x: U16 = widen(p)
    const b: U16 = widen(by)
    const y = narrow[U8](x + ((255 - x) * b / 255)) else {
        return 255
    }
    return y
}
