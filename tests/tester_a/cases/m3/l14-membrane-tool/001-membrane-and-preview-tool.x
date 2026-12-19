// case: 膜读写、普通工具与 Preview 草稿工具（含 draft 内的 ?）
// stage: lower
// expect: ok
choice DraftErr {
    too_large
}

/// 共享膜。
membrane CanvasMem @1 {
    from shared "Local\\l14_canvas"
    field rev: U64 at 0x00 read
    field gain: U8 at 0x08 write layered
}

/// 调光线。
strand Dimmer @1 {
    need mem: CanvasMem@1
    var current: U8 = 10

    weave {
        mem.gain <~ current
    }

    fn check_delta(by: U8) -> Result[U8, DraftErr] {
        if by > 100 {
            return err(DraftErr.too_large)
        }
        return ok(by)
    }

    /// 读取当前修订号。
    tool revision() -> U64 {
        return mem.rev
    }

    /// 预览调光并提交。
    tool adjust(by: U8) -> Preview[U8] {
        draft {
            const ok_by = check_delta(by: by)?
            return ok_by
        }
        apply(next_gain) {
            set current = next_gain
            log("applied=\{current}")
        }
    }
}