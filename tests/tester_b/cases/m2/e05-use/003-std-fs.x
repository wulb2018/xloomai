// case: use std.模块
// stage: names
// expect: ok
use std.fs

fn show() {
    log(fs.join(folder: "a", name: "b.txt"))
}
