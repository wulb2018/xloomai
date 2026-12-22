use std.encode
use std.hash
use std.text

fn bytes(s: String) -> Bytes {
    const b = encode.from_hex(s) else {
        fail("不是十六进制：\{s}")
    }
    return b
}

test "Base64" {
    // RFC 4648 的例子。
    const plain = ["", "f", "fo", "foo", "foob", "fooba", "foobar"]
    const coded = ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg==", "Zm9vYmE=", "Zm9vYmFy"]
    for i in 0..plain.len() {
        const b = plain[i].bytes()
        expect encode.base64(b) == coded[i]
        expect encode.base64_url(b) == text.replace(s: coded[i], old: "=", new: "")
        expect encode.from_base64(coded[i]) == some(b)
        expect encode.from_base64(encode.base64_url(b)) == some(b)
    }
    expect encode.base64(bytes("fbefff")) == "++//"
    expect encode.base64_url(bytes("fbefff")) == "--__"
    expect encode.from_base64("--__") == some(bytes("fbefff"))
    expect encode.from_base64("+-_/") == encode.from_base64("++//")
    for s in [
        "Z",
        "Zg=",
        "Zg===",
        "=",
        "==",
        "====",
        "Zg==Zg==",
        "Z===",
        "Zh==",
        "Zm9=",
        "Zm9v\n",
        "Zm 9v",
        "Zm9v中",
        "Zg==\n",
        "Z=g=",
    ] {
        expect encode.from_base64(s) == none
    }
}

test "十六进制" {
    expect encode.hex("".bytes()) == ""
    expect encode.hex("猫 a".bytes()) == "e78cab2061"
    expect encode.from_hex("00FfA9") == some(bytes("00ffa9"))
    expect encode.hex(bytes("00FfA9")) == "00ffa9"
    for s in ["0", "0g", "g0", "0x00", " 00", "猫", "@0", "0`", "/0", "0:"] {
        expect encode.from_hex(s) == none
    }
}

test "百分号" {
    expect encode.percent("a-b.c_d~9Z") == "a-b.c_d~9Z"
    expect encode.percent("a b&c=d/e?f+g%") == "a%20b%26c%3Dd%2Fe%3Ff%2Bg%25"
    expect encode.percent("猫") == "%E7%8C%AB"
    expect encode.from_percent("%E7%8c%ab+%20") == some("猫+ ")
    expect encode.from_percent("") == some("")
    expect encode.from_percent("%41") == some("A")
    for s in ["%", "%4", "a%4", "%4g", "%g4", "%%41", "%FF", "%E7%8C", "%+1"] {
        expect encode.from_percent(s) == none
    }
}

test "SHA-256 和 HMAC" {
    const abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    expect encode.hex(hash.sha256("abc".bytes())) == abc
    expect encode.hex(
        hash.sha256("".bytes()),
    ) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    const message = "what do ya want for nothing?".bytes()
    const code = "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    expect encode.hex(hash.hmac_sha256(key: "Jefe".bytes(), message: message)) == code
    expect hash.sha256("abc".bytes()).len() == 32
}

/// 记着上次的摘要。
strand Seen @1 {
    keep last: Bytes = hash.sha256("".bytes())

    /// 和上次不一样时记下来。
    /// body: 内容
    tool changed(body: String) -> Bool {
        const now = hash.sha256(body.bytes())
        if now == last {
            return false
        }
        set last = copy(now)
        return true
    }
}

test "结果存进线里" {
    const seen = weave Seen
    expect not seen.changed("")
    expect seen.changed("a")
    expect not seen.changed("a")
    expect seen.changed("b")
}
