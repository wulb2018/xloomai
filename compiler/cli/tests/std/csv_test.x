use std.csv
use std.text

fn rows(s: String) -> List[List[String]] {
    const out = csv.parse(s) else |e| {
        fail("\{s}：\{e}")
    }
    return out
}

test "读" {
    expect rows("") == []
    expect rows("a,b\n1,2\n") == [["a", "b"], ["1", "2"]]
    expect rows("a,b\r\n1,2") == [["a", "b"], ["1", "2"]]
    expect rows("a\rb") == [["a"], ["b"]]
    expect rows("a,\n,b\n,\n") == [["a", ""], ["", "b"], ["", ""]]
    expect rows("a,") == [["a", ""]]
    expect rows(",") == [["", ""]]
    expect rows("\n\na\n\n\nb\n\n") == [["a"], ["b"]]
    expect rows("\"a,b\",\"x\"\"y\",\"1\n2\"\n") == [["a,b", "x\"y", "1\n2"]]
    expect rows("\"\"") == [[""]]
    expect rows("\"\"\"\"") == [["\""]]
    expect rows("\"\",\"\"\n") == [["", ""]]
    expect rows(" a , \"b\" ") == [[" a ", " \"b\" "]]
    expect rows("a\"b\",c") == [["a\"b\"", "c"]]
    expect rows("\u{FEFF}姓名,年龄\n小明,8\n") == [["姓名", "年龄"], ["小明", "8"]]
    expect rows("\u{FEFF}") == []
    expect rows("\u{FEFF}\"a\"") == [["a"]]
    expect rows("\"a\r\nb\"") == [["a\r\nb"]]
}

test "读不出" {
    expect csv.parse("a\n\"b") == err(csv.CsvErr.syntax(line: 2, reason: "the quotes never end"))
    expect csv.parse("\"a\nb\nc") == err(csv.CsvErr.syntax(line: 1, reason: "the quotes never end"))
    expect csv.parse("\"a\r\nb\rc\nd\"e") == err(csv.CsvErr.syntax(line: 4, reason: "there is more text after the closing quote"))
    expect csv.parse("\"a\" ,b").is_err()
    expect csv.parse("\"").is_err()
    expect csv.parse("\"\"\"").is_err()
}

test "带表头" {
    const t = csv.parse_table("name,age\n小明,8\n\n\"a,b\",\n") else |e| {
        fail("\{e}")
    }
    expect t.len() == 2
    expect t[0].get("name") == some("小明")
    expect t[0].keys() == ["name", "age"]
    expect t[1].get("name") == some("a,b")
    expect t[1].get("age") == some("")
    expect csv.parse_table("") == ok([])
    expect csv.parse_table("a,b\n") == ok([])
    expect csv.parse_table("a,b\n1,2\n\n\"x\ny\"\n") == err(
        csv.CsvErr.columns(line: 4, want: 2, got: 1),
    )
    expect csv.parse_table("a,b\n1,2,3\n") == err(csv.CsvErr.columns(line: 2, want: 2, got: 3))
    expect csv.parse_table("a,b,a\n") == err(csv.CsvErr.same_name("a"))
    expect csv.write_table(
        columns: ["age", "name", "city"],
        rows: t,
    ) == "age,name,city\n8,小明,\n,\"a,b\",\n"
}

test "写了再读" {
    const all = [
        ["a", "b,c"],
        ["x\"y", ""],
        [""],
        ["1\n2", "\r"],
        [" ", "猫"],
        ["", ""],
        ["\"\"", ","],
    ]
    const s = csv.write(all)
    expect s == "a,\"b,c\"\n\"x\"\"y\",\n\"\"\n\"1\n2\",\"\r\"\n ,猫\n,\n\"\"\"\"\"\",\",\"\n"
    expect rows(s) == all
    expect csv.write([]) == ""
    expect text.lines(csv.write([["a"], ["b"]])) == ["a", "b"]
}
