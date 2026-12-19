// expect: error X0171 @ 5
use app.shapes

fn make() {
    const p = shapes.Point.origin()
    log(p)
}
