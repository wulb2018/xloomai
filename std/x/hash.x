// 标准库 std.hash：摘要和签名（spec/std.md 第 15 节）。结果是 32 个字节，要文字用 `encode.hex`。

/// SHA-256 摘要。
pub native fn sha256(b: Bytes) -> Bytes

/// 用密钥 `key` 算 `message` 的 HMAC-SHA-256，用来签名、核对签名。
pub native fn hmac_sha256(key: Bytes, message: Bytes) -> Bytes
