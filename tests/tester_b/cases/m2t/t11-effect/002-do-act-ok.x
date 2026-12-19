// case: act 用 do 调用
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    weave {
    }

    act ping() {
        forward {
        }
        backward {
        }
    }

    fn go() {
        do ping()
    }
}
