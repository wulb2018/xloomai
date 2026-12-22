// case: 007-sema-errors-still-fmt
// stage: fmt
// expect: ok

pub fn BadName(x:I64)->I64{
    const v=x+1*2
    return foo(v)
}

test "ordinary file with test"{
    assert(1==1)
}
