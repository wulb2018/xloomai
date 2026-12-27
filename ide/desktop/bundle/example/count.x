use std.json

record Length {
    text: String
    scalars: I64
    utf8: I64
}

/// 按原始参数边界报告每段文字的 Unicode 码点数和 UTF-8 长度。
strand Count @1 {
    /// 返回按传入顺序排列的 JSON 数组。空参数保留。
    /// args: 用户逐段提供的文字
    tool main(args: List[String]) -> String {
        var result: List[Length] = []
        for s in args {
            result.push(Length { text: s, scalars: s.chars().len(), utf8: s.bytes().len() })
        }
        return json.encode(result)
    }
}
