// 与 spec/xir-examples/{clock,till}.xir 配套。用文件名 shop.x 构建以保持接口名义。
/// 用于模拟报价服务的延迟。
interface Ticker @1 {
    /// 等待指定毫秒数。
    /// ms: 毫秒数
    fn tick(ms: I64)
}

/// 商店的结算服务。
interface Bank @1 {
    /// 结算一件商品。
    /// item: 商品名称
    fn charge(item: String) -> I64
    /// 查询单价。
    /// item: 商品名称
    fn quote(item: String) -> I64
}

/// 统一定价的小店。
strand Prices @1 {
    need ticker: Ticker@1
    /// 结算与报价。
    give bank: Bank@1

    weave {
        provide bank = self
    }

    fn charge(item: String) -> I64 {
        ticker.tick(ms: 10)
        return 12
    }

    fn quote(item: String) -> I64 {
        ticker.tick(ms: 20)
        return 12
    }
}
