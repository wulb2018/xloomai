// case: reweave 在当前降级阶段报 X1101
// stage: lower
// expect: error X1101 @ 7
/// 升级线。
strand Upgrader @1 {
    fn upgrade() {
        reweave {
            insert "next.xs"
        }
    }
}