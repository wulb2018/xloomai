# 10　不停机升级

## 换线

一根线可以在程序运行时换成新版本，其他线照常工作。旧版本的 `keep` 会交给新版本。

第 1 版：

```x
/// 计数器。
strand Counter @1 {
    keep value: I64 = 0

    /// 加一，返回新的值。
    tool bump() -> I64 {
        set value = value + 1
        return value
    }
}
```

第 2 版，每次加十：

```x
/// 计数器。
strand Counter @2 {
    keep value: I64 = 0

    /// 加十，返回新的值。
    tool bump() -> I64 {
        set value = value + 10
        return value
    }
}
```

两版分别存成 `v1/counter.x`、`v2/counter.x`，编译到两个目录：

```powershell
x build v1/counter.x --out build1
```

```powershell
x build v2/counter.x --out build2
```

先用第 1 版加一次，再换成第 2 版加一次：

```powershell
xhost build1/counter.Counter.xs --call-json '1.bump={}' --replace 1 build2/counter.Counter.xs --call-json '1.bump={}'
```

```text
1.bump = 1
1.bump = 11
```

换线是“要么成功，要么没换”：新版本启动失败，会自动退回旧版本，状态也不会丢。

## 状态的样子变了

新旧版本的 `keep` 按**名字**对应：

| 新版本里 | 结果 |
|---|---|
| 名字、类型都没变 | 原样带过去 |
| 新加了一个 `keep` | 用初值，不用另外写什么 |
| 类型变了 | 要写 `migrate`，否则宿主拒绝换线，旧版本继续运行 |
| 改了名字，或者删掉了 | 旧的值就没了，**没有提醒** |

例如播放器第 1 版的设置只有名字，`keep settings: Settings`，`Settings` 里只有 `name`。第 2 版加了音量：

```x
/// 第 1 版的设置，只用来迁移。
record SettingsV1 {
    name: String
}

/// 设置。
record Settings {
    name: String
    volume: I64
}

/// 播放器。
strand Player @2 {
    keep settings: Settings = Settings { name: "默认", volume: 50 }

    migrate settings from SettingsV1 as old {
        return Settings { name: old.name, volume: 50 }
    }

    /// 现在的设置，显示成一行。
    tool show() -> String {
        return "\{settings.name}，音量 \{settings.volume}"
    }
}
```

`migrate` 说明旧的怎么变成新的。做法是把旧的记录改个名字留在源码里，照着它写转换。

## 让应用改自己

应用可以读写自己的源码、运行测试、编译，再换上新版本。通常分成两根线：

- **主控线**一直开着，负责改源码和换线；
- **干活的线**放全部功能，换的只是它。

流程是：改源码 → 测试 → 不通过就改回去 → 通过就编译 → 换上。最后一步写成：

```text
reweave {
    replace work with image
}
```

`work` 是主控线对干活的线的依赖，`image` 是编译出来的文件。

这种能力默认是关着的。用户启动时要指明哪根线能改哪个目录、能换哪根线，它只能碰那个目录里的源码。

完整的例子见 [`spec/examples/self_update`](../../spec/examples/self_update/main.x)。

## 控制别的语言写的程序

Go、C、Python、Rust 写的程序可以开放一块共享内存，X 直接读写里面的数据，速度和读写自己的变量差不多。在 X 里用 `membrane`（膜）声明这块内存的样子：

```x
/// 游戏引擎开放的内存。
membrane Engine @1 {
    from shared "demo.engine"
    /// 现在的帧率。
    field fps: F64 at 0 read
    /// 画质，0 最低，10 最高。
    field quality: I32 at 8 write
}

/// 帧率低时调低画质。
strand Tuner @1 {
    need engine: Engine@1

    weave {
        if engine.fps < 50.0 {
            engine.quality <~ 3
        }
    }

    /// 现在的帧率。
    tool fps() -> F64 {
        return engine.fps
    }
}
```

- `at 0`、`at 8` 是数据在内存里的位置，要和对方约定好。
- `<~` 是**压上**一个值。线拆出时，自动恢复成压上之前的值。

对方程序怎么开放内存，见 [膜的说明](../../membrane/README.md)，里面有 Go、C 和 Python 的例子。
