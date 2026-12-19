// case: together for 的 limit 可以是同一类加法
// stage: syntax
// expect: ok
fn f(docs: List[String], n: I64) {
    const summaries = together for doc in docs limit n + 1 {
        doc
    }
}
