// 给画布提亮的线：草稿 / 许可 / 提交，依赖的织入与拆出。
use acme_canvas

/// 给画布提亮。
///
/// 模型先看预览，经许可才写回。
strand Relight @2 {
    need canvas: acme_canvas.Canvas@1
    need audit: Audit@1 optional
    need metrics: Metrics@1 optional

    /// 当前的提亮档位。
    give relight: Brightener@1

    keep current: U8 = 0

    weave {
        const layer = do canvas.add_layer(name: "relight")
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
    tool brighten(by: U8 in 1..=128) -> Preview[Gray8] {
        draft {
            const src = canvas.read()
            return src.map(|p| p + ((255 - p) * by / 255))
        }
        apply(result) {
            fire canvas.write_if(rev: result.basis, pixels: result.value)?
                compensate none
            set current = by
        }
    }
}
