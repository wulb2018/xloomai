// 相册：读写用户放行的文件夹，运行用户放行的程序（fs.md）。
use std.fs
use std.process
use std.text

/// 相册。
strand Album @1 {
    need photos: fs.Folder@1
    need viewer: process.Program@1 optional

    /// 看图的程序叫什么，没有放行时是空的。
    var viewer_name: String = ""

    during viewer {
        do name_viewer(viewer.place())
    }

    act name_viewer(place: String) {
        forward {
            set viewer_name = copy(place)
        }
        backward {
            set viewer_name = copy("")
        }
    }

    /// 有多少张照片，包括里面的文件夹。
    tool count() -> Result[I64, fs.FsErr] {
        var folders = [""]
        var found = 0
        var next = 0
        while next < folders.len() {
            const here = folders.get(next).unwrap_or("")
            set next = next + 1
            for e in photos.list(here)? {
                if e.is_folder {
                    folders.push(e.path)
                }
                if e.extension() == "jpg" {
                    set found = found + 1
                }
            }
        }
        return ok(found)
    }

    /// 在相册的说明后面加一行。
    /// line: 内容
    tool describe(line: String len 1..=2000) -> Result[Unit, fs.FsErr] uses fire {
        fire photos.append(path: "说明.txt", data: "\{line}\n".bytes())?
            compensate none
        return ok(())
    }

    /// 把一张照片放进一个文件夹。
    /// name: 照片，例如 `海边.jpg`
    /// folder: 文件夹，没有就新建，例如 `2025`
    tool sort_into(name: String, folder: String) -> Result[Unit, fs.FsErr] uses fire {
        fire photos.make_folder(folder)?
            compensate none
        fire photos.rename(path: name, to: fs.join(folder: folder, name: name))?
            compensate none
        return ok(())
    }

    /// 现在能用来看图的程序。
    tool viewer_place() -> String {
        return viewer_name
    }
}

/// 问程序的版本。
strand Asker @1 {
    need viewer: process.Program@1

    /// 程序的版本。
    tool version() -> Result[String, process.ProcessErr] uses fire {
        const out = fire viewer.run(process.Call.of(["--version"]))?
            compensate none
        if not out.is_ok() {
            return ok("它说没有做成：\{text.decode_lossy(out.err).trim()}")
        }
        return ok(text.decode_lossy(out.out).trim())
    }
}
