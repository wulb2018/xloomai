// case: use 模块 as 别名，并且用到这个别名
// stage: names
// expect: ok
use std.math as calc

fn show() {
    log(calc.sqrt(1.0))
}
