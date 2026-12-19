// expect: error X0170 @ 5
use app.shapes

fn caller() -> I64 {
    return shapes.secret()
}
