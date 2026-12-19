// case: together for 少了 in
// stage: syntax
// expect: error X0020 @ 5
fn f(docs: List[String]) {
    const summaries = together for doc docs {
        doc
    }
}
