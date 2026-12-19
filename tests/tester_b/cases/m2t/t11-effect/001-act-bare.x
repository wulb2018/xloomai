// case: 调用 act 必须写 do
// stage: types
// expect: error X0440 @ 17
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
        ping()
    }
}
