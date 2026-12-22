test "找得到标题" {
    weave Index
    const ask = weave Ask
    expect ask.find(text: "猫") == ok("猫的习性\n怎样养猫\n")
    expect ask.find(text: "*") == err(SearchErr.bad_query(reason: "不支持通配符"))
}
