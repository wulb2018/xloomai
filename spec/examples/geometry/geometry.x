// 方法、会修改接收者的方法、类型上的函数（v0.2）。
// 这个文件属于包 geometry 的根模块 geometry；同目录的 geometry_test.x 也属于这个模块。
use std.math

/// 平面上的一个点。
pub record Point {
    x: F64
    y: F64
}

/// 原点。
pub fn Point.origin() -> Point {
    return Point { x: 0.0, y: 0.0 }
}

/// 到另一个点的距离。
/// p: 起点
/// to: 终点
pub fn (p: Point) dist(to: Point) -> F64 {
    const dx = p.x - to.x
    const dy = p.y - to.y
    return math.sqrt((dx * dx) + (dy * dy))
}

/// 平移。会修改接收者，所以只能对 var 调用。
/// dx: 横向移动多少
/// dy: 纵向移动多少
pub fn (var p: Point) shift(dx: F64, dy: F64) {
    set p.x = p.x + dx
    set p.y = p.y + dy
}

/// 方向。
pub choice Direction {
    north
    east
    south
    west
}

/// 顺时针转 90 度。
pub fn (d: Direction) turn_right() -> Direction {
    return match d {
        north => Direction.east
        east => Direction.south
        south => Direction.west
        west => Direction.north
    }
}
