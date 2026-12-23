// `trial`：没做成时恢复字段，提前离开（grammar.md 6.3）。

record Item {
    name: String
    tags: List[String]
}

/// 被测的线。
strand Box @1 {
    var n: I64 = 0
    var names: List[String] = ["甲", "乙"]
    var item: Item = Item { name: "原来", tags: ["一"] }
    var stock: Map[String, I64] = Map.new()
    var log_lines: List[String] = []
    var undone: I64 = 0
    keep untouched: I64 = 7

    /// 直接改一个数。
    tool number() -> I64 {
        trial {
            set n = 5
            require n < 3
        } otherwise {
            return n
        }
        return -1
    }

    /// 改列表、记录、映射，隔着函数改，再失败。
    tool deep(fails: Bool) -> String {
        trial {
            names.push(copy("丙"))
            set names[0] = copy("改了")
            set item.name = copy("新的")
            item.tags.push(copy("二"))
            change()
            set untouched = 8
            require not fails
        } otherwise {
            return "撤回：\{show()}"
        }
        return "做成：\{show()}"
    }

    fn change() {
        stock.insert(key: copy("梨"), value: 1)
        inner()
    }

    fn inner() {
        set n = n + 100
    }

    /// 现在的样子。
    tool show() -> String {
        return "\{n} \{names} \{item.name} \{item.tags} \{stock} \{untouched}"
    }

    act mark(s: String) {
        forward {
            log_lines.push(copy(s))
        }
        backward {
            log_lines.pop()
            set undone = undone + 1
            set n = n + 1000
        }
    }

    /// 撤回 `do` 的时候又改了 `n`，另外记了一笔。
    tool with_do() -> String {
        trial {
            set n = 3
            do mark("a")
            do mark("b")
            require log_lines.len() > 5
        } otherwise {
            return "\{n} \{log_lines} \{undone}"
        }
        return "?"
    }

    /// 嵌套、循环、等待。
    tool nested() -> List[I64] {
        var out: List[I64] = []
        for i in 0..4 {
            trial {
                set n = n + 1
                wait 1s
                trial {
                    set n = n + 10
                    require i % 2 == 0
                } otherwise {
                    out.push(n)
                }
                require i < 3
            } otherwise {
                out.push(-n)
            }
            out.push(n)
        }
        return out
    }

    /// 从块里返回：算成功，不恢复。
    tool leave() -> I64 {
        trial {
            set n = 42
            if n == 42 {
                return n
            }
            require false
        }
        return -1
    }
}

test "数" {
    const b = weave Box
    expect b.number() == 0
}

test "列表、记录、映射和隔着函数改的" {
    const b = weave Box
    const before = b.show()
    expect b.deep(true) == "撤回：\{before}"
    expect b.show() == before
    expect b.deep(true) == "撤回：\{before}"
    const done = b.deep(false)
    expect done == "做成：\{b.show()}"
    expect b.show() != before
}

test "往前做时改过的放回去，只在撤销时改的留着" {
    const b = weave Box
    expect b.with_do() == "0 [] 2"
}

test "嵌套和等待" {
    const b = weave Box
    const r = b.nested()
    expect r == [11, 12, 12, 23, 24, -23, 23]
}

test "从块里返回" {
    const b = weave Box
    expect b.leave() == 42
    expect b.show().starts_with("42")
}

/// 提前离开。
strand Early @1 {
    var n: I64 = 0

    fn bad() -> Result[I64, String] {
        return err("坏")
    }

    /// `?` 离开。
    tool q() -> Result[I64, String] {
        trial {
            set n = 5
            const x = bad()?
            set n = x
        }
        return ok(n)
    }

    /// break 离开。
    tool b() -> I64 {
        for i in 0..3 {
            trial {
                set n = n + 1
                if i == 1 {
                    break
                }
                continue
            }
        }
        return n
    }
}

test "问号离开" {
    const b = weave Early
    expect b.q() == err("坏")
}

test "break 和 continue 离开" {
    const b = weave Early
    expect b.b() == 2
}

/// 更多离开的办法。
strand Ways @1 {
    var n: I64 = 0
    var log_lines: List[String] = []

    act mark(s: String) {
        forward {
            log_lines.push(copy(s))
        }
        backward {
            wait 1s
            log_lines.pop()
        }
    }

    fn check(i: I64) -> Result[String, String] {
        if i > 2 {
            return err("第 \{i} 个坏了")
        }
        return ok("好 \{i}")
    }

    /// 两层 `trial`、循环、`hold` 里的 `?`，撤销时还要等。
    tool deep() -> Result[List[String], String] {
        var out: List[String] = []
        trial {
            do mark("外")
            set n = n + 1
            for i in 0..5 {
                trial {
                    do mark("内 \{i}")
                    set n = n + 10
                    hold {
                        const s = check(i)?
                        wait 1s
                        out.push(s)
                    }
                }
            }
        } otherwise {
            return err("不该到这里")
        }
        return ok(out)
    }

    /// 成功离开以后，`do` 还算数。
    tool keep_it() -> Option[I64] {
        for i in 0..5 {
            trial {
                trial {
                    do mark("留下 \{i}")
                    if i == 1 {
                        return some(i)
                    }
                    if i == 0 {
                        continue
                    }
                }
            }
        }
        return none
    }

    /// `none` 离开。
    tool empty() -> Option[I64] {
        trial {
            do mark("x")
            const v = nothing()?
            return some(v)
        }
        return some(1)
    }

    fn nothing() -> Option[I64] {
        return none
    }

    /// `together` 里的 `?`。
    tool both() -> Result[Unit, String] {
        trial {
            set n = 77
            together {
                a: check(1)?
                b: check(9)?
            }
        }
        return ok(())
    }

    /// 现在的样子。
    tool show() -> String {
        return "\{n} \{log_lines}"
    }
}

test "里面几层都撤回" {
    const w = weave Ways
    expect w.deep() == err("第 3 个坏了")
    expect w.show() == "0 []"
}

test "做成的留下" {
    const w = weave Ways
    expect w.keep_it() == some(1)
    expect w.show() == "0 [\"留下 0\", \"留下 1\"]"
}

test "none 离开" {
    const w = weave Ways
    expect w.empty() == none
    expect w.show() == "0 []"
}

test "together" {
    const w = weave Ways
    expect w.both() == err("第 9 个坏了")
    expect w.show() == "0 []"
}
