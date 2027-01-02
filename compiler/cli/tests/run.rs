//! `x new`、`x run`（spec/run.md）。`xhost` 要和 `x` 在同一个目录，先 `cargo build --workspace`。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("x-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("能建目录");
        Dir(dir)
    }

    /// 运行 `x`，返回退出码、标准输出和标准错误。
    fn x(&self, args: &[&str], input: &str) -> (i32, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_x"))
            .args(args)
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("能运行 x");
        // 只调用一次时它不读输入，可能已经退出。
        let _ = child.stdin.take().expect("有标准输入").write_all(input.as_bytes());
        let o = child.wait_with_output().expect("能等到结果");
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        (o.status.code().unwrap_or(-1), text(&o.stdout), text(&o.stderr))
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).expect("写得进去");
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn has_host() -> bool {
    let host = format!("xhost{}", std::env::consts::EXE_SUFFIX);
    let found = Path::new(env!("CARGO_BIN_EXE_x")).with_file_name(host).is_file();
    assert!(found, "先运行 cargo build --workspace，`x run` 要用 xhost");
    found
}

#[test]
fn new_project_works_at_once() {
    let d = Dir::new("new");
    // `List` 是预置名字，线名要避开。
    for name in ["my_app", "list"] {
        assert_eq!(d.x(&["new", name], "").0, 0);
        assert_eq!(d.x(&["fmt", "--check", name], "").0, 0);
        let (code, out, err) = d.x(&["test", name], "");
        assert_eq!(code, 0, "{out}{err}");
    }
    for bad in ["my_app", "My", "if", "a-b", "9a"] {
        assert_eq!(d.x(&["new", bad], "").0, 2, "{bad}");
    }
}

#[test]
fn replacing_parts_taken_from_other_owners() {
    assert!(has_host());
    let d = Dir::new("owners");
    d.write("owners.x", r#"record Cell {
    xs: List[I64]
}

record Bag {
    xs: List[List[I64]]
}

fn (var b: Bag) take() -> List[I64] {
    return b.xs.pop().unwrap_or([])
}

/// Ownership checks.
strand Demo @1 {
    var rows: List[List[I64]] = [[4], [5]]
    var table: Map[I64, List[I64]] = Map.new()
    var bag: Bag = Bag { xs: [[7]] }

    /// Replace values from another owner.
    tool run() -> I64 {
        var todo = [[1], [2], [3]]
        var total = 0
        for i in 0..2 {
            var out: List[List[I64]] = [[0]]
            out.push(todo.pop().unwrap_or([]))
            set total = total + out[1][0]
            for j in 0..2 {
                set out[1] = [j]
            }
            set total = total + out[1][0] + i
        }
        set table[0] = copy([6])
        var items = [[0]]
        var front = [[0]]
        var last = [[0]]
        items.push(rows.pop().unwrap_or([]))
        front.insert(index: 0, item: table.remove(0).unwrap_or([]))
        set last[0] = bag.take()
        var d = Cell { xs: [0] }
        set d.xs = rows.pop().unwrap_or([])
        wait 1ms
        set total = total + front[0][0] + last[0][0] + items[1][0] + d.xs[0]
        for i in 0..2 {
            set items = [[i]]
            set front = [[i]]
            set last = [[i]]
            set d = Cell { xs: [i] }
        }
        var more = [[11], [8], [9], [10]]
        for i in 0..1 {
            var m: Map[I64, List[I64]] = Map.new()
            m.insert(key: 0, value: more.pop().unwrap_or([]))
            var n: Map[I64, List[I64]] = Map.new()
            set n[0] = more.pop().unwrap_or([])
            var t = Cell { xs: [0] }
            set t.xs = more.pop().unwrap_or([])
            var u: Map[I64, List[I64]] = Map.new()
            u.update(key: 0, start: [], f: |xs| more.pop().unwrap_or(xs))
            set total = total + u[0][0]
            set total = total + m[0][0] + n[0][0] + t.xs[0] + i
            for j in 0..2 {
                set m[0] = [j]
                set n[0] = [j]
                set t.xs = [j]
                set u[0] = [j]
            }
        }
        return total
    }
}
"#);
    let (code, out, err) = d.x(&["run", "owners.x", "run"], "");
    assert_eq!((code, out.as_str()), (0, "68\n"), "{err}");
}

const DESK: &str = r#"/// 柜台。
strand Desk @1 {
    keep total: I64 = 0

    /// 收钱。
    /// amount: 金额
    /// note: 备注
    tool add(amount: I64 in 1..=100, note: Option[String]) -> Result[I64, String] {
        if note == some("坏") {
            return err("不收")
        }
        set total = total + amount
        return ok(total)
    }

    /// 清空。
    tool clear() -> Preview[String] {
        draft {
            return "要清掉 \{total}"
        }
        apply(plan) {
            log(plan)
            set total = 0
        }
    }
}
"#;

#[test]
fn recursive_parts_live_until_their_last_use() {
    assert!(has_host());
    let d = Dir::new("recursive");
    d.write("tree.x", r#"choice Tree {
    end(value: I64)
    fork(a: Tree, b: Tree)
}

/// 检查深复制和拆树。
strand Demo @1 {
    /// 每次留下右子树。
    tool walk() -> I64 {
        var t = Tree.end(10)
        for i in 0..200 {
            set t = Tree.fork(a: Tree.end(i), b: t)
        }
        var rest = copy(t)
        var total = 0
        for i in 0..200 {
            match rest {
                end(_) => {
                    return -1
                }
                fork(l, r) => {
                    if l != Tree.end(199 - i) {
                        return -2
                    }
                    set total = total + 1
                    set rest = r
                }
            }
        }
        match t {
            fork(a, b) => {
                set t = b
                wait 1ms
                if a == Tree.end(199) and b == t and rest == Tree.end(10) {
                    return total
                }
            }
            end(_) => {
                return -3
            }
        }
        return -4
    }
}
"#);
    let (code, out, err) = d.x(&["run", "tree.x", "walk"], "");
    assert_eq!((code, out.as_str()), (0, "200\n"), "{err}");
}

#[test]
fn one_call_prints_its_result() {
    assert!(has_host());
    let d = Dir::new("once");
    d.write("desk.x", DESK);
    let x = |args: &[&str]| d.x(&[&["run", "desk.x"], args].concat(), "");
    let ok = |out: &str| (0, out.to_string());
    let two = |(code, out, _): (i32, String, String)| (code, out);
    assert_eq!(two(x(&["add", "amount=30"])), ok("30\n"));
    assert_eq!(two(x(&["Desk.add", "7", "午 饭"])), ok("7\n"));
    assert_eq!(two(x(&["add", r#"{"amount": 5}"#, "--json"])), ok("{\"ok\": 5}\n"));
    // 失败的写到标准错误。
    let (code, out, err) = x(&["add", "1", "坏"]);
    assert_eq!((code, out.as_str(), err.as_str()), (1, "", "failed: 不收\n"));
    assert_eq!(x(&["add", "amount=101"]).0, 1);
    assert_eq!(x(&["add"]).0, 2);
    assert_eq!(x(&["sub"]).0, 2);
    // 数据留在 `--state` 里；没有人点头就不清。
    let state = ["--state", "data"];
    assert_eq!(two(x(&[&["add", "9"][..], &state].concat())), ok("9\n"));
    assert_eq!(two(x(&[&["clear"][..], &state].concat())), (1, "要清掉 9\n".into()));
    assert_eq!(two(x(&[&["clear", "--yes"][..], &state].concat())), ok("要清掉 9\n"));
    assert_eq!(two(x(&[&["add", "1"][..], &state].concat())), ok("1\n"));
}

#[test]
fn lines_are_done_in_order() {
    assert!(has_host());
    let d = Dir::new("talk");
    d.write("desk.x", DESK);
    let lines = "add 1\nadd amount=2 note=\"a b\"\nadd\nclear\nn\nclear\ny\nadd 4\nexit\nadd 5\n";
    let (code, out, err) = d.x(&["run", "desk.x"], lines);
    assert_eq!((code, out.as_str()), (0, "1\n3\n要清掉 3\n要清掉 3\n4\n"), "{err}");
    assert!(err.contains("missing arguments: amount"), "{err}");
    // 输入完了，做完就停；要点头的事没有人回答，当作不同意。
    let (code, out, err) = d.x(&["run", "desk.x"], "clear");
    assert_eq!((code, out.as_str()), (0, "要清掉 0\n"), "{err}");
    assert!(err.contains("not carried out"), "{err}");
}

#[test]
fn missing_permissions_are_listed() {
    assert!(has_host());
    let d = Dir::new("ask");
    d.write(
        "notes.x",
        "use std.fs\n\n/// 笔记。\nstrand Notes @1 {\n    need folder: fs.Folder@1\n\n    /// 有几个。\n    tool count() -> Result[I64, fs.FsErr] {\n        return ok(folder.list(\"\")?.len())\n    }\n}\n",
    );
    let (code, out, err) = d.x(&["run", "notes.x", "count", "--wait-ms", "300"], "");
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("--allow-read notes.Notes.folder="), "{err}");
    fs::create_dir(d.0.join("in")).expect("能建目录");
    d.write("in/a.txt", "a");
    let folder = format!("notes.Notes.folder={}", d.0.join("in").display());
    let (code, out, err) = d.x(&["run", "notes.x", "count", "--allow-read", &folder], "");
    assert_eq!((code, out.as_str(), err.as_str()), (0, "1\n", ""));
}
