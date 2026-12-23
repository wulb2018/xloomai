# 6　有副作用的操作

有的操作只影响自己，有的会影响外面。X 把影响外面的操作分成三类，调用时必须写明是哪一类：

| 类别 | 例子 | 调用时写 | 出了问题 |
|---|---|---|---|
| 可以撤销 | 加一个图层、改一个设置 | `do` | 自动撤回 |
| 撤不回来 | 发邮件、下单、发请求 | `fire ... compensate ...` | 执行补救 |
| 花钱 | 调用大模型 | `pay ... within ...` | 超出预算就停 |

看代码时，搜这三个词就能找到所有会产生后果的地方。

## 可以撤销：`act` 和 `do`

```x
/// 画布，用文字代替图层。
strand Canvas @1 {
    var layers: List[String] = []

    /// 加一个图层，返回它的位置。
    act add_layer(name: String) -> I64 {
        forward {
            layers.push(copy(name))
            return layers.len() - 1
        }
        backward(index) {
            layers.remove(index)
        }
    }

    /// 加一组图层。有一个名字是空的，就一个也不加。
    /// names: 图层的名字
    tool add_all(names: List[String]) -> Bool {
        trial {
            for name in names {
                require not name.is_empty()
                do add_layer(name)
            }
        } otherwise {
            return false
        }
        return true
    }

    /// 现在有几个图层。
    tool count() -> I64 {
        return layers.len()
    }
}
```

- `act` 同时写出怎么做（`forward`）和怎么撤（`backward`）。做的时候返回的值，会交给撤的时候用。
- **`trial` 是“试一试”**：`require` 的条件不成立时，里面做过的 `do` 全部撤回，改过的线的数据恢复原样，再执行 `otherwise`。里面的 `?` 遇到错误也一样撤回，然后把错误交给调用的人。用 `return` 离开算做成了，做过的都留下。
- 线被拆出或者断线时，它做过的所有 `do` 也会按相反的顺序撤回。

## 撤不回来：`fire`

```x
/// 邮件服务。
interface Mail @1 {
    /// 发一封，返回编号。
    fn send(to: String, body: String) -> Result[U64, MailErr] uses fire
    /// 再发一封，说明上一封作废。
    fn apologize(id: U64) uses fire
}

/// 发不出去。
pub choice MailErr {
    refused
}

/// 通知客户。
strand Notice @1 {
    need mail: Mail@1

    /// 通知一位客户，返回邮件编号。
    /// who: 收件人
    tool notify(who: String) -> Result[U64, MailErr] uses fire {
        const id = fire mail.send(to: who, body: "您的订单已发货")?
            compensate mail.apologize(it)
        return ok(id)
    }
}
```

- `compensate` 后面写补救的办法：邮件发出去了，后面的步骤却失败，就再发一封说明。`it` 是刚才发送的结果。没有补救办法就写 `compensate none`，表示已经想过了。
- 会这样做的函数，签名里要写 `uses fire`。调用它的人看签名就知道有后果，也必须写 `fire`。

## 花钱：`pay`

```x
/// 会回答问题的模型。
interface Model @1 {
    /// 回答一个问题。
    fn ask(q: String) -> Result[String, ModelErr] uses pay
}

/// 没有回答。
pub choice ModelErr {
    busy
}

/// 总结文章。
strand Summary @1 {
    need model: Model@1

    /// 用一句话总结。
    /// body: 文章
    tool summarize(body: String) -> Result[String, ModelErr | OverBudget] uses pay {
        return pay model.ask("用一句话总结：\{body}") within 2000tok, 8s
    }
}
```

`within 2000tok, 8s` 是预算：最多 2000 个 token，最多 8 秒，可以只写一个。超出时得到 `err(OverBudget)`，所以返回类型里要写上它。想换一句话告诉用户时，在 `match` 里写 `err(OverBudget) => "太久了，下次再试"`。

## 先看草稿：`Preview`

有些工具改动很大，希望先给人看一眼。返回 `Preview` 的工具分两步：`draft` 算出结果给人看，同意以后才执行 `apply`。

```x
/// 存文章的地方。
interface Pages @1 {
    /// 读全文。
    fn load(name: String) -> String
    /// 换掉全文。
    fn save(name: String, body: String) uses fire
}

/// 改文章。
strand Editor @1 {
    need pages: Pages@1

    /// 把文章里的一个词全部换掉。先给人看改完的样子。
    /// name: 哪一篇
    /// old: 原来的词
    /// new: 换成什么
    tool replace_word(name: String, old: String, new: String) -> Preview[String] uses fire {
        draft {
            return swap(body: pages.load(name), old: old, new: new)
        }
        apply(result) {
            fire pages.save(name: name, body: result)
                compensate none
        }
    }
}

fn swap(body: String, old: String, new: String) -> String {
    var out = ""
    var first = true
    for part in body.split(old) {
        if first {
            set out = part
            set first = false
        } else {
            set out = "\{out}\{new}\{part}"
        }
    }
    return out
}
```

`draft` 里不能有副作用，编译器会检查。所以在人同意之前，什么也不会被改动。

## 哪里不能写

启动时执行的 `weave`、`during`，以及 `act` 里，不能写 `fire` 和 `pay`。线可能因为依赖来来去去启动很多次，如果启动就发邮件，会发出很多封。把它们写在工具里。
