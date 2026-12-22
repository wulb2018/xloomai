// 测试里用假的文件夹和程序，不碰真的（fs.md 第 6 节）。
use std.fs
use std.process
use std.text
use std.time

/// 内存里的文件夹，只有一层文件夹。
strand FakeFolder @1 {
    /// 假的文件夹。
    give photos: fs.Folder@1
    var files: Map[String, String] = Map.new()

    weave {
        for name in ["海边.JPG", "2025/山.jpg", "说明.txt"] {
            files.insert(key: name, value: "")
        }
        provide photos = self
    }

    fn place() -> String {
        return "D:/照片"
    }

    fn can_write() -> Bool {
        return true
    }

    fn list(path: String) -> Result[List[fs.Entry], fs.FsErr] {
        var out: List[fs.Entry] = []
        if path.is_empty() {
            out.push(entry(path: "2025", is_folder: true))
        }
        for f in files.keys() {
            const inside = f.contains("/")
            if inside != path.is_empty() {
                out.push(entry(path: f, is_folder: false))
            }
        }
        return ok(out)
    }

    fn about(path: String) -> Result[fs.Entry, fs.FsErr] {
        if not files.contains(path) {
            return err(fs.FsErr.missing(path))
        }
        return ok(entry(path: path, is_folder: false))
    }

    fn read_text(path: String) -> Result[String, fs.FsErr] {
        const found = files.get(path) else {
            return err(fs.FsErr.missing(path))
        }
        return ok(found)
    }

    fn read(path: String, start: I64, len: I64) -> Result[Bytes, fs.FsErr] {
        const all = read_text(path)?
        return ok(text.slice(s: all, start: start, end: start + len).bytes())
    }

    fn write(path: String, data: Bytes) -> Result[Unit, fs.FsErr] uses fire {
        files.insert(key: copy(path), value: copy(text.decode_lossy(data)))
        return ok(())
    }

    fn append(path: String, data: Bytes) -> Result[Unit, fs.FsErr] uses fire {
        const old = files.get(path).unwrap_or("")
        files.insert(key: copy(path), value: copy("\{old}\{text.decode_lossy(data)}"))
        return ok(())
    }

    fn make_folder(path: String) -> Result[Unit, fs.FsErr] uses fire {
        return ok(())
    }

    fn rename(path: String, to: String) -> Result[Unit, fs.FsErr] uses fire {
        const old = files.remove(path) else {
            return err(fs.FsErr.missing(path))
        }
        files.insert(key: copy(to), value: copy(old))
        return ok(())
    }

    fn remove(path: String) -> Result[Unit, fs.FsErr] uses fire {
        files.remove(path)
        return ok(())
    }

    /// 一个文件的内容。
    tool content(name: String) -> String {
        return files.get(name).unwrap_or("没有")
    }
}

fn entry(path: String, is_folder: Bool) -> fs.Entry {
    return fs.Entry {
        path: path,
        is_folder: is_folder,
        size: 0,
        modified: time.Instant { unix_ns: 0 },
    }
}

/// 假的看图程序。
strand FakeViewer @1 {
    /// 假的程序。
    give viewer: process.Program@1

    weave {
        provide viewer = self
    }

    fn place() -> String {
        return "D:/看图.exe"
    }

    fn run(call: process.Call) -> Result[process.Output, process.ProcessErr] uses fire {
        const asked = call.args.get(0).unwrap_or("")
        const said = "看图 \{asked}\n"
        return ok(process.Output { code: 0, out: said.bytes(), err: "".bytes(), is_cut: false })
    }
}

test "数照片，扩展名不分大小写" {
    weave FakeFolder
    const a = weave Album
    expect a.count() == ok(2)
}

test "写说明，整理照片" {
    const f = weave FakeFolder
    const a = weave Album
    const r1 = fire a.describe("暑假拍的")
        compensate none
    expect r1.is_ok()
    expect f.content("说明.txt") == "暑假拍的\n"
    const r2 = fire a.sort_into(name: "海边.JPG", folder: "2025")
        compensate none
    expect r2.is_ok()
    expect f.content("2025/海边.JPG") == ""
    const r3 = fire a.sort_into(name: "没有.jpg", folder: "2025")
        compensate none
    expect r3 == err(fs.FsErr.missing("没有.jpg"))
}

test "程序放行以后才有" {
    weave FakeFolder
    const a = weave Album
    expect a.viewer_place() == ""
    weave FakeViewer
    expect a.viewer_place() == "D:/看图.exe"
    const v = weave Asker
    const r4 = fire v.version()
        compensate none
    expect r4 == ok("看图 --version")
}

test "路径" {
    expect fs.join(folder: "", name: "a.txt") == "a.txt"
    expect fs.join(folder: "b", name: "a.txt") == "b/a.txt"
    const e = entry(path: "x/y/a.TAR.GZ", is_folder: false)
    expect e.name() == "a.TAR.GZ"
    expect e.extension() == "gz"
    expect entry(path: "x/readme", is_folder: false).extension() == ""
    expect entry(path: "x/v1.2", is_folder: true).extension() == ""
}
