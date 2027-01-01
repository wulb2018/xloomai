use std.testing
use std.text

const story = "The cat sat.\nA dog ran.\n\nthe Cat left.\r\ncafé"

test "挑出有这段文字的行" {
    const t = weave testing.FakeTerminal
    const m = weave Main
    t.type_in(story)
    expect m.main(["cat"]) == 0
    expect t.output() == "The cat sat.\n"
    expect t.errors() == ""
}

test "不分大小写，带行号" {
    const t = weave testing.FakeTerminal
    const m = weave Main
    t.type_in(story)
    expect m.main(["-in", "CAT"]) == 0
    expect t.output() == "1:The cat sat.\n4:the Cat left.\n"
}

test "反过来挑，最多两行" {
    const t = weave testing.FakeTerminal
    const m = weave Main
    t.type_in(story)
    expect m.main(["-v", "cat", "--limit=2"]) == 0
    expect t.output() == "A dog ran.\n\n"
}

test "看上去一样的字就算一样" {
    const t = weave testing.FakeTerminal
    const m = weave Main
    t.type_in(story)
    expect m.main([text.nfd("café")]) == 0
    expect t.output() == "café\n"
}

test "统计" {
    const t = weave testing.FakeTerminal
    const m = weave Main
    t.type_in("one two\nthree 👨‍👩‍👧\n")
    expect m.main(["--stats", ""]) == 0
    expect t.output() == "lines       2\nwords       4\ncharacters  14\nlongest     one two\n"
}

test "没有挑到，退出码是 1" {
    const t = weave testing.FakeTerminal
    const m = weave Main
    t.type_in(story)
    expect m.main(["-c", "bird"]) == 1
    expect t.output() == "0\n"
}

test "参数写错和帮助" {
    const t = weave testing.FakeTerminal
    const m = weave Main
    expect m.main([]) == 2
    expect m.main(["cat", "--limit", "-1"]) == 2
    expect t.output() == ""
    expect t.errors().contains("--limit must not be negative")
    expect m.main(["--help"]) == 0
    expect t.output().contains("--ignore-case")
}

test "在终端里标出来" {
    const t = weave testing.FakeTerminal
    const m = weave Main
    t.be_terminal()
    t.type_in(story)
    expect m.main(["cat"]) == 0
    expect t.output() == "The \u{1b}[31mcat\u{1b}[39m sat.\n"
}
