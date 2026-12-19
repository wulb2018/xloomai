// case: 工具写了 uses fire 就可以在 apply 里 fire
// stage: types
// expect: ok
fn shout(text: String) uses fire {
    log(text)
}

/// 盒子。
strand Box @1 {
    weave {
    }

    /// 亮一点。
    tool brighten() -> Preview[I64] uses fire {
        draft {
            return 1
        }
        apply(result) {
            fire shout(text: "\{result}") compensate log("x")
        }
    }
}
