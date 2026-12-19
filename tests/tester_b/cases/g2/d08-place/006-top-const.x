// case: 顶层常量的值不能是 together
// stage: syntax
// expect: error X0028 @ 4
const r = together {
    left: 1
}
