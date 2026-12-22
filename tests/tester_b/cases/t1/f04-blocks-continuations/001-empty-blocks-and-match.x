// case: 001-empty-blocks-and-match
// stage: fmt
// expect: ok

/// 空块、空 match 与只有注释的块。
interface EmptyIface @1 {
}

record EmptyRec {
}

fn empty_fn() {
}

fn blocks(x: Option[I64]) -> I64 {
    const a = x else {
    }
    const b = match x {
    }
    if true {
        // 只有注释不能变成 {}
    }
    return 0
}

strand EmptyStrand @1 {
    weave {
    }

    act noop() -> Unit {
        forward {
        }
        backward(x) {
        }
    }
}
