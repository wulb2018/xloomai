// case: together for 的变量没用到不报
// stage: names
// expect: ok
fn f(docs: List[String]) {
    const summaries = together for doc in docs limit 4 {
        1
    }
    log("\{summaries}")
}
