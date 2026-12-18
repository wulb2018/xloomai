// case: match 可以当作返回值
// stage: syntax
// expect: ok
fn area(shape: Shape) -> F64 {
    return match shape {
        circle(radius) => 3.14159 * (radius * radius)
        rect(w, h) => w * h
        empty => 0.0
    }
}
