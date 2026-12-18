// 单元测试（v0.2）。文件名以 _test.x 结尾，才能写 test 块。
// 测试文件和 geometry.x 属于同一个模块，可以直接用 Point、Direction，包括没写 pub 的声明。
use geometry.stack

test "原点到 (3, 4) 的距离是 5" {
    const a = Point.origin()
    const b = Point { x: 3.0, y: 4.0 }
    expect a.dist(to: b) == 5.0
}

test "平移会修改 var 变量" {
    var p = Point.origin()
    p.shift(dx: 1.0, dy: 2.0)
    expect p.x == 1.0 and p.y == 2.0
}

test "栈顶是最后压入的元素" {
    var s: stack.Stack[I64] = stack.Stack.empty()
    s.push(1)
    s.push(2)
    expect s.top() == some(2)
}

test "空栈的栈顶是 none" {
    const s: stack.Stack[I64] = stack.Stack.empty()
    expect s.top() == none
}

test "连转四次回到原方向" {
    var d = Direction.north
    var turns = 0
    while turns < 4 {
        set d = d.turn_right()
        set turns = turns + 1
    }
    expect d == Direction.north
}

/// 表格测试的一行：终点和期望的距离。测试文件里的声明只有测试能看见。
record DistCase {
    to: Point
    want: F64
}

test "从原点出发的距离" {
    const cases = [
        DistCase { to: Point { x: 3.0, y: 4.0 }, want: 5.0 },
        DistCase { to: Point { x: 0.0, y: 0.0 }, want: 0.0 },
        DistCase { to: Point { x: -6.0, y: 8.0 }, want: 10.0 },
    ]
    for c in cases {
        expect Point.origin().dist(to: c.to) == c.want
    }
}
