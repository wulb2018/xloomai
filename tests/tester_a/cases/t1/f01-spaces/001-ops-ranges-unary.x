// case: 001-ops-ranges-unary
// stage: fmt
// expect: ok

/// 空格：运算符、范围、一元负号、标点与问号。
fn spaces_ops(a:I64 in 1..=128,b:I64)->Result[I64,String|RangeErr]{
    const x=a- -b
    const y=neg(-1)
    for i in -5..5{
        log("\{i}")
    }
    const v=load()?"读配置"
    const w=get()?.field
    const z=get()?[0]
    const k=wrap(x:get()?)
    return ok(-x+y+v+w+z+k)
}

fn neg(n:I64)->I64{
    return -n
}
