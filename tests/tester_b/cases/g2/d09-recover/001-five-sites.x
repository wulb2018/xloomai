// case: 互不相关的五处错误都要报出来
// stage: syntax
// expect: error X0025 @ 10
// expect: error X0026 @ 15
// expect: error X0027 @ 18
// expect: error X0028 @ 21
// expect: error X0431 @ 28
/// 一条线。
strand Panel @1 {
    fn (p: Point) dist() {
        return 1
    }
}

test "说明" { }

fn check() {
    expect ready
}

const r = together {
    left: 1
}

fn same() {
    const pair = together {
        left: 1
        left: 2
    }
}
