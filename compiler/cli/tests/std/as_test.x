// `weave 线 as 键`（spec/testing.md 3.1）。宿主做好以后移到 `../std/`（需求单 075 的 A）。
use std.fs
use std.testing

/// 把照片抄到备份里。
strand Backup @1 {
    need photos: fs.Folder@1
    need backup: fs.Folder@1

    /// 抄一个文件。
    /// path: 文件
    tool save(path: String) -> Result[Unit, fs.FsErr] uses fire {
        const body = photos.read_text(path)?
        fire backup.write(path: path, data: body.bytes())?
            compensate none
        return ok(())
    }
}

test "换名字织入两个" {
    const photos = weave testing.FakeFolder as photos
    const backup = weave testing.FakeFolder as backup
    const b = weave Backup
    photos.put(path: "a.txt", body: "1")
    fire b.save("a.txt")?
        compensate none
    expect photos.paths() == ["a.txt"]
    expect backup.content("a.txt") == some("1")
    expect backup.folder.read_text("a.txt") == ok("1")
}

test "没有换名字的配不上" {
    weave testing.FakeFolder as photos
    weave testing.FakeFolder
    const b = weave Backup
    expect testing.call_json(
        h: b,
        name: "save",
        args: "{\"path\": \"a\"}",
    ) == err(testing.ToolErr.inactive)
}

test "提前拆出，再织入一个" {
    const first = weave testing.FakeFolder as photos
    weave testing.FakeFolder as backup
    const b = weave Backup
    testing.remove(first)
    expect testing.call_json(
        h: b,
        name: "save",
        args: "{\"path\": \"a\"}",
    ) == err(testing.ToolErr.inactive)
    const again = weave testing.FakeFolder as photos
    again.put(path: "a", body: "2")
    fire b.save("a")?
        compensate none
}
