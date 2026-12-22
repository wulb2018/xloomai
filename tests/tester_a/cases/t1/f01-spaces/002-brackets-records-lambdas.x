// case: 002-brackets-records-lambdas
// stage: fmt
// expect: ok

/// 坐标。
record Point{
    x:I64
    y:I64
}

/// 空记录。
record Empty{}

/// 方法接收者圆括号。
fn(p:Point)dist(other:Point)->I64{
    const a=Point{x:1,y:2}
    const b=Empty{}
    const xs:List[I64]=[ 1 , 2 , 3 ]
    const first=xs [ 0 ]
    const f=| u , v |u+v
    const g=| |0
    const r=may_fail()else|e|{
        return 0
    }
    if not(a.x==b.x){
        return(a.x+f(1,2)+g()+first+r)
    }
    return p.x-other.x
}

/// 动作与草稿示例。
strand S @1{
    act do_it(x:I64)->I64{
        forward{
            return x
        }
        backward( x ){
            log("undo")
        }
    }

    tool preview_it(x:I64)->Preview[I64]{
        draft{
            return x
        }
        apply( x ){
            return ok(x)
        }
    }
}
