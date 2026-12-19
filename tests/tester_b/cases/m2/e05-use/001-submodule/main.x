use app.shapes

fn total() -> I64 {
    const c = shapes.Circle { r: 2 }
    log(c)
    return shapes.area()
}
