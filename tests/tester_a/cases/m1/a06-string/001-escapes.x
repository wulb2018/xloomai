// case: 字符串中的所有合法转义与空字符串
// stage: syntax
// expect: ok
fn strs() {
    const empty = ""
    const esc = "\n\r\t\0\\\"\'"
    const uni = "\u{41}\u{1F600}"
}