// case: together for 的块里什么都没写
// stage: syntax
// expect: error X0020 @ 6
fn f(docs: List[String]) {
    const summaries = together for doc in docs {
    }
}
