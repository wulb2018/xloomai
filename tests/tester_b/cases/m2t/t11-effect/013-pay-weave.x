// case: 织入体里不能写 pay
// stage: types
// expect: error X0442 @ 11
fn cost() uses pay {
    log("x")
}

/// 盒子。
strand Box @1 {
    weave {
        const r = pay cost() within 1tok
        match r {
            ok(_) => {}
            err(_) => {}
        }
    }
}
