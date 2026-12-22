// 测试里调用返回 `Preview` 的工具：先看草稿，再提交（spec/testing.md 3.3）。宿主做好以后移到 `../std/`。
use std.testing
use std.text

/// 账目。
interface Tally @1 {
    /// 加上一笔。
    act add(n: I64)
    /// 现在一共多少。
    fn sum() -> I64
}

/// 记账的地方。
strand Book @1 {
    /// 账目。
    give tally: Tally@1

    var total: I64 = 0

    weave {
        provide tally = self
    }

    act add(n: I64) {
        forward {
            set total = total + n
        }
        backward {
            set total = total - n
        }
    }

    fn sum() -> I64 {
        return total
    }
}

/// 记事。
strand Notes @1 {
    need tally: Tally@1

    var lines: List[String] = ["买菜", "跑步", "买书"]
    var shown: I64 = 0

    /// 删掉带这个词的行：先列出要删的。
    /// word: 要找的词
    tool clear(word: String) -> Preview[List[String]] {
        draft {
            check(good: not word.is_empty(), why: "要写一个词")?
            return lines.filter(|l| l.contains(word))
        }
        apply(hit) {
            do tally.add(hit.len())
            check(good: not hit.is_empty(), why: "没有要删的")?
            set lines = copy(lines.filter(|l| not hit.contains(l)))
        }
    }

    /// 只算个数。
    /// more: 每个加进去的数
    tool total(more: List[I64]) -> Preview[I64] {
        draft {
            return more.sum()
        }
        apply(n) {
            set shown = n + more.len()
        }
    }

    /// 现在有哪些。
    tool all() -> List[String] {
        return lines
    }

    /// 上次提交算出来的数。
    tool last() -> I64 {
        return shown
    }
}

/// 不成立就说明原因。
fn check(good: Bool, why: String) -> Result[Unit, String] {
    if good {
        return ok(())
    }
    return err(why)
}

test "先看草稿，提交了才做" {
    const b = weave Book
    const n = weave Notes
    const d = n.clear("买")
    expect d.value == ["买菜", "买书"]
    expect n.all().len() == 3
    expect d.approve() == ok(())
    expect n.all() == ["跑步"]
    expect b.tally.sum() == 2
}

test "不提交就什么也没做" {
    const b = weave Book
    const n = weave Notes
    const d = n.clear("跑")
    expect d.value.len() == 1
    expect n.all().len() == 3
    expect b.tally.sum() == 0
}

test "一份草稿只能提交一次" {
    const b = weave Book
    const n = weave Notes
    const d = n.clear("跑")
    expect d.approve() == ok(())
    expect d.approve() == err(testing.ApproveErr.gone)
    expect b.tally.sum() == 1
    expect n.all().len() == 2
}

test "提交失败，做过的撤销" {
    const b = weave Book
    const n = weave Notes
    do b.tally.add(5)
    const d = n.clear("游泳")
    expect d.value.is_empty()
    match d.approve() {
        ok(_) => {
            expect false
        }
        err(failed(m)) => {
            expect m.contains("没有要删的")
        }
        err(gone) => {
            expect false
        }
    }
    expect b.tally.sum() == 5
    expect n.all().len() == 3
}

test "线拆出以后，草稿作废，内容还能看" {
    const b = weave Book
    const n = weave Notes
    const d = n.clear("买")
    testing.remove(n)
    expect d.approve() == err(testing.ApproveErr.gone)
    expect d.value == ["买菜", "买书"]
    expect b.tally.sum() == 0
}

test "几份草稿可以不按顺序提交，参数留到那时" {
    const b = weave Book
    const n = weave Notes
    var more = [1, 2]
    const first = n.total(more)
    more.push(100)
    const second = n.total(more)
    expect first.value == 3
    expect second.value == 103
    expect second.approve() == ok(())
    expect n.last() == 106
    expect first.approve() == ok(())
    expect n.last() == 5
    expect b.tally.sum() == 0
}

test "草稿可以传给函数" {
    const b = weave Book
    const n = weave Notes
    expect joined(n.clear("买")) == "买菜、买书"
    expect b.tally.sum() == 0
}

/// 草稿里的内容连成一句。
/// d: 草稿
fn joined(d: testing.Draft[List[String]]) -> String {
    return text.join(parts: d.value, sep: "、")
}
