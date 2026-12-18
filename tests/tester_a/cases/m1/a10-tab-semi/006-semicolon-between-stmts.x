// case: 同一行用分号分隔两条语句报错 X0021
// stage: syntax
// expect: error X0021 @ 5
fn f() {
    const a = 1; const b = 2
}