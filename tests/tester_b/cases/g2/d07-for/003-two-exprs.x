// case: together for 的块里写了两个表达式
// stage: syntax
// expect: error X0020 @ 7
fn f(docs: List[String]) {
    const summaries = together for doc in docs {
        doc
        doc
    }
}
