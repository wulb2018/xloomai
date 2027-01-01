# 5　线

一个 X 应用由几根线组成。每根线负责一件事，有自己的状态，通过**接口**和别的线打交道。

## 线里有什么

```x
/// 记账。
strand Ledger @1 {
    keep total: I64 = 0
    var today: I64 = 0

    /// 记一笔，返回新的余额。
    /// amount: 金额，单位是分，支出写负数
    /// note: 用途
    tool add(amount: I64, note: String len 1..=50) -> I64 {
        set total = total + amount
        set today = today + 1
        log("\{note}：\{yuan(amount)}")
        return total
    }

    /// 现在的余额。
    tool balance() -> I64 {
        return total
    }

    fn yuan(cents: I64) -> String {
        return "\{cents / 100} 元"
    }
}
```

| 写法 | 含义 |
|---|---|
| `keep` | 状态。换成新版本时保留 |
| `var` | 状态。每次重新启动这根线时重新开始 |
| `tool` | 用户和大模型能调用的工具 |
| `fn` | 只在这根线里用的函数 |

**关掉以后还在不在，看怎么启动。** 启动时写了 `--state 目录`，`keep` 就存在那个目录里，下次用同一个目录启动会接着用；没写，关掉就没有了。IDE 做出来的软件总是存的。不要把密码、图片和很大的内容放进 `keep`。

一根线同一时刻只做一件事，所以读写自己的状态不用加锁。不同的线同时运行。

线里还可以写 `const`、`act`（[第 6 章](06-effects.md)）、`migrate`（[第 10 章](10-upgrade.md)）。线里的成员都不写 `pub`：工具本来就是公开的，给别的线用的函数写进接口。

## 工具要写给大模型看

编译器根据工具的名字、说明、参数的类型和范围，生成给大模型看的说明。`x tools 目录` 能打印出来。写好它有三个要点：

- 说明写清楚做什么、什么时候用、返回什么。
- 每个参数写一行 `/// 名字: 说明`，带上单位。
- 尽量限制范围：`I64 in 1..=100`、`String len 1..=50`。超出范围时工具根本不会执行。

大模型用 JSON 传参数。大多数类型看名字就知道怎么写，这几种要留意：

| X 里 | JSON 里 |
|---|---|
| 时长 `Duration` | `"8s"`、`"250ms"` |
| 字节 `Bytes` | Base64 文字 |
| `Option` | 可以不写，或者写 `null` |
| 选择 | `"cash"`；带数据的写 `{"card": {"last4": "1234"}}` |
| `Map[String, V]` | 对象。键不是文字时，写成 `[[键, 值], ...]` |
| `Result` | `{"ok": ...}` 或 `{"err": ...}` |

参数和结果里不能有接口、`json.Value` 和 `Option[Option[T]]`，它们变不成这样的 JSON（X0409）。

## 存进状态要写 `copy`

```x
/// 便签。
strand Notes @1 {
    keep items: List[String] = []

    /// 加一条。
    tool add(body: String) {
        items.push(copy(body))
    }

    /// 全部便签。
    tool all() -> List[String] {
        return items
    }
}
```

调用时传进来的文字、列表，放在一块临时的内存里，调用结束就回收。要长期保存就写 `copy(...)`，忘了写编译器会提醒。数字和 `Bool` 不用。

## 接口：线和线怎么连起来

两根线不直接认识对方。一方**提供**一个接口，另一方**需要**它，运行时由宿主配对。

```x
/// 发消息的地方。
interface Messenger @1 {
    /// 发一条，返回发出去的字数。
    /// body: 内容
    fn post(body: String) -> I64
}

/// 发到日志里。
strand LogMessenger @1 {
    /// 发消息的地方。
    give messenger: Messenger@1

    weave {
        provide messenger = self
    }

    fn post(body: String) -> I64 {
        log(body)
        return body.chars().len()
    }
}

/// 每天的问候。
strand Morning @1 {
    need messenger: Messenger@1

    /// 发出今天的问候。
    /// name: 对方的名字
    tool say(name: String) -> I64 {
        return messenger.post("早上好，\{name}")
    }
}
```

- `interface` 只写有哪些函数，不写怎么做。
- `give 名字: 接口@版本` 表示提供它。线里要写出接口的每个函数，参数的名字和类型都要一样。
- `weave { }` 是线启动时执行的代码，`provide messenger = self` 表示“用我自己提供它”。
- `need 名字: 接口@版本` 表示需要它。没有别的线提供时，这根线先等着。
- **两边的名字要一样。** 上面都叫 `messenger`，所以配得上。一边叫 `messenger`、一边叫 `sender`，就会说`missing dependency`。

这样做的好处：把 `LogMessenger` 换成发微信的线，`Morning` 一个字也不用改；测试时换成假的线，就不会真的发出去。

## 依赖来了又走

依赖默认是必需的：它离开，这根线就暂停；它回来，这根线再启动。写成 `optional` 就不会暂停，但只能在 `during` 里用：

```x
/// 屏幕上的提示灯。
interface Lamp @1 {
    /// 点亮。
    /// color: 颜色
    act turn_on(color: String)
}

/// 工作状态。
strand Status @1 {
    need lamp: Lamp@1 optional

    during lamp {
        do lamp.turn_on("绿")
    }
}
```

`during lamp` 的意思是“灯在的时候”。灯来了就执行，灯走了、或者这根线被拆出，里面做过的事自动撤回。

## 名字和版本

`@1` 是版本号。接口改得不兼容时加一，旧的线照样用旧版。线的版本号在[换新版本](10-upgrade.md)时用。
