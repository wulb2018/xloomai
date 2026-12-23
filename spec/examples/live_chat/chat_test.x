// 用假的 net.Live 测：不联网，不用等。
use std.net
use std.testing

fn look_later(chat: Chat) -> String {
    wait 3s
    return chat.so_far()
}

test "字一段一段地出来" {
    const web = weave testing.FakeLive
    web.answer(part: "/v1/chat", chunks: ["data: 从前\n\n", "data: 有座", "山\n\n"])
    web.slow_down(2s)
    const chat = weave Chat
    const both = together {
        done: fire chat.ask("{}")
            compensate none
        half: look_later(chat)
    }
    expect both.half == "从前"
    expect both.done == ok(())
    expect chat.so_far() == "从前有座山"
    expect web.requests()[0].header("authorization").is_some()
}

test "中途断了，已经收到的还在" {
    const web = weave testing.FakeLive
    web.break_off(part: "", chunks: ["data: 从前\n\n"], why: net.NetErr.closed)
    const chat = weave Chat
    const r = fire chat.ask("{}")
        compensate none
    expect r == err(net.NetErr.closed)
    expect chat.so_far() == "从前"
}
