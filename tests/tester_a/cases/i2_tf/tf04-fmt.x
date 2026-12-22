// case: tf04-together-fire-fmt
// stage: fmt
// expect: ok

/// together 里 fire compensate 排版。
strand Fmt @1 {
    tool run(xs: List[String]) -> List[String] uses fire {
        const a = together {
            x: fire api.call(s: "a") compensate api.undo_it(id: it)
            y: fire api.call(s: "b") compensate none
        }
        return together for s in xs limit 2 {
            fire api.call(s: s) compensate api.undo_it(id: it)
        }
    }
}
