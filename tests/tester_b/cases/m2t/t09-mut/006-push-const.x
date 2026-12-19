// case: 不能对 const 列表调用会修改它的方法
// stage: types
// expect: error X0711 @ 6
fn f() {
    const xs: List[I64] = [1]
    xs.push(item: 2)
}
