// case: apply 里 fire 时工具要写 uses fire
// stage: types
// expect: error X0441 @ 19
fn shout(text: String) uses fire {
    log(text)
}

/// 盒子。
strand Box @1 {
    weave {
    }

    /// 亮一点。
    tool brighten() -> Preview[I64] {
        draft {
            return 1
        }
        apply(result) {
            fire shout(text: "\{result}") compensate log("x")
        }
    }
}
