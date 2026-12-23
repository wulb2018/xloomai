// case: reweave insert 在 XIR 0.2 下正常降级（按 K2 答疑更新）
// stage: lower
// expect: ok
/// 升级线。
strand Upgrader @1 {
    fn upgrade() uses reweave {
        const r = reweave {
            insert "next.xs"
        }
        log("\{r}")
    }
}