// case: 不认识的单位后缀 kg 报错 X0005
// stage: syntax
// expect: error X0005 @ 5
fn f() {
    const a = 10kg
}