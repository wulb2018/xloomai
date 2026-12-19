// expect: error X0170 @ 5
use demo.shapes

fn f() {
    const x = shapes.gone
    log("\{x}")
}
