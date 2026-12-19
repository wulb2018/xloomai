// case: together for 的块里只写一个表达式
// stage: syntax
// expect: ok
fn f(docs: List[String]) {
    const summaries = together for doc in docs {
        doc
    }
}
