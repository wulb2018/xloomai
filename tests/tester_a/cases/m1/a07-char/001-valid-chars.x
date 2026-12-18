// case: 合法的字符字面量（ASCII、中文、转义、Unicode）
// stage: syntax
// expect: ok
fn chars() {
    const a = 'x'
    const b = '中'
    const c = '\n'
    const d = '\r'
    const e = '\t'
    const f = '\0'
    const g = '\\'
    const h = '\"'
    const i = '\''
    const j = '\u{41}'
    const k = '\u{1F600}'
}