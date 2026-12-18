// case: during 可以嵌套
// stage: syntax
// expect: ok
fn f() {
    during audit {
        during metrics {
            wait 1s
        }
    }
}
