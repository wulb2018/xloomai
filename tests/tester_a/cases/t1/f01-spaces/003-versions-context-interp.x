// case: 003-versions-context-interp
// stage: fmt
// expect: ok

/// 接口声明处版本号。
pub interface Api@1{
    /// 查询。
    fn query(s:String len 1..=10,limit:I64)->String
}

/// 膜声明处版本号。
membrane Mem@1{
    from shared "demo"
    field v:I64 at 0 write
}

/// 状态记录。
record State@1{
    n:I64
}

/// 线声明与引用处版本号、上下文词、插值、进制与注释。
strand Worker@1{
    need api:Api @1
    need m:Mem @1
    give out:Api @1
    keep st:State@1=State{n:0}

    weave{
        const len=1_000_000
        const hex=0xFF_00
        const bin=0b1010_0101
        const msg="hi\n\{len+hex+bin}"   //行尾注释
        m.v<~len
        log(msg)
    }
}
