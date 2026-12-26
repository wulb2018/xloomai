use pulse

/// 独立回放应用，无图形和声音依赖。
strand Replay @1 {
    /// 从给定场景开始，返回这批输入后的完整状态。
    tool simulate(
        balls: List[pulse.Body],
        inputs: List[pulse.Input],
    ) -> Result[pulse.World, pulse.Problem] {
        const initial = pulse.start(balls)?
        return pulse.replay(current: initial, inputs: inputs)
    }

    /// 续播另一个应用的快照。
    tool resume(
        current: pulse.World,
        inputs: List[pulse.Input],
    ) -> Result[pulse.World, pulse.Problem] {
        return pulse.replay(current: current, inputs: inputs)
    }
}
