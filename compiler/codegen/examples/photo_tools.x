// 给 Relight 的两个可选依赖提供本地日志服务。

/// 操作记录。
interface Audit @1 {
    fn note(text: String)
}

/// 活动跟踪。
interface Metrics @1 {
    act track(name: String) commutes
}

/// 在宿主日志中显示操作记录。
strand Journal @1 {
    /// 画布操作记录。
    give audit: Audit@1
    weave {
        provide audit = self
    }
    fn note(text: String) {
        log(text)
    }
}

/// 显示活动的开始和结束。
strand Monitor @1 {
    /// 跟踪当前活动。
    give metrics: Metrics@1
    weave {
        provide metrics = self
    }
    act track(name: String) commutes {
        forward {
            log("开始跟踪 \{name}")
        }
        backward {
            log("结束跟踪 \{name}")
        }
    }
}
