# 12　文件和程序

## 一个依赖就是一个文件夹

X 的程序不能随便打开电脑上的文件。它在线里写下"我要一个文件夹"，由你决定给哪一个：

```x
use std.fs

/// 相册。
strand Album @1 {
    need photos: fs.Folder@1

    /// 有几张照片。
    tool count() -> Result[I64, fs.FsErr] {
        var found = 0
        for e in photos.list("")? {
            if e.extension() == "jpg" {
                set found = found + 1
            }
        }
        return ok(found)
    }

    /// 写一份说明，放在相册里。
    /// about: 说明
    tool describe(about: String) -> Result[Unit, fs.FsErr] uses fire {
        fire photos.write(path: "说明.txt", data: about.bytes())?
            compensate none
        return ok(())
    }
}
```

- `need photos: fs.Folder@1`：`photos` 就是你给的那个文件夹。代码里的路径都从它开始算，例如 `2026/海边.jpg`，出不去。
- 还没有给的时候，这根线先等着，它的工具用不了，别的线照常工作。给了以后马上就能用。
- 写文件撤不回来，所以用 [`fire`](06-effects.md)。`remove` 是放进回收站，不会直接删掉。
- 名字以 `.` 开头的文件、指到别处的链接，它看不到。

要两个文件夹，就写两个 `need`。

## 怎样给它

用 IDE 做的软件，点里面的按钮，会弹出系统的选文件夹窗口。标题和按钮写着它要的是"只能看"还是"能看也能改"。你选过以后就记住了，下次打开不用再选；电脑里放密码和系统文件的地方、整个磁盘，选了也不给。

在终端里运行时写在参数里：

```text
xhost --allow-read album.Album.photos=D:\照片 build/album.Album.xs --serve
```

`--allow-read` 只能看，`--allow-write` 能看也能改。等号左边是"包名.线名.依赖的名字"。

## 运行别的程序

`std.process` 用同样的办法运行你装好的程序：线里写 `need git: process.Program@1`，你决定 `git` 是哪个程序。它只能运行这一个，也不经过命令行。它运行起来有你自己的权限，信得过才给。

用 IDE 做软件时，智能体会先问你可不可以用这个程序。在终端里写在参数里，要写完整的路径：

```text
xhost --allow-program photos.History.git="C:\Program Files\Git\cmd\git.exe" build/photos.History.xs --serve
```

限定的时间到了、软件关掉了，它启动的程序也一起结束。Windows 上只能给 `.exe` 和 `.com`。

全部的规则见 [`spec/fs.md`](../../spec/fs.md)，大一点的例子是 [`spec/examples/album`](../../spec/examples/album/main.x)。
