// case: act 后面不能再写 undo
// stage: types
// expect: error X0440 @ 21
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

    fn note(text: String) {
        log(text)
    }

    fn go() {
        do ping() undo note(text: "off")
    }
}
