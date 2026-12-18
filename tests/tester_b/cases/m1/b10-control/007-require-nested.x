// case: 写在 trial 里的嵌套块中的 require 是允许的
// stage: syntax
// expect: ok
fn f() {
    trial {
        if ready {
            require engine.fps >= 60.0
        }
    }
}
