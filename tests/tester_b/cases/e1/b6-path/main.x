use widgets

/// 用路径依赖。
strand App @1 {
    weave {
    }

    /// 读依赖里的答案。
    tool n() -> I64 {
        return widgets.answer()
    }
}
