use std.window

/// 对一组按到达次序传入的消息，只收集输入法确认提交的文字。
pub fn commits(
    id: window.WindowId,
    size: window.Size,
    messages: List[window.Message],
) -> Option[List[String]] {
    const initial = window.begin(id: id, size: size) else {
        return none
    }
    var state = initial
    var values: List[String] = []
    for message in messages {
        match state.receive(message) {
            submit(value) => {
                values.push(value)
            }
            ended => {
                break
            }
            _ => {}
        }
    }
    return some(values)
}
