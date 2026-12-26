/// 场景中的运动体，坐标原点在左上。
pub record Body {
    x: I64
    y: I64
    dx: I64
    dy: I64
}

/// 可重放的时钟和场景，单位为逻辑像素和固定步。
pub record World {
    balls: List[Body]
    paddle: I64
    tick: I64
    phase: I64
    sequence: I64
    paused: Bool
    skipped: I64
    contacts: I64
    misses: I64
    flash: I64
}

/// 输入按帧编号，elapsed_us 是上一帧到本帧的单调时间差。
pub record Input {
    sequence: I64
    elapsed_us: I64
    direction: I64
    paused: Bool
}

/// 一次未交付部分状态的失败。
pub choice Problem {
    invalid
    sequence_gap
    exhausted
    asset
}

/// 逻辑场地 960 × 600，圆心不能越过左右墙。
pub fn valid(b: Body) -> Bool {
    return b.x >= 12 and b.x <= 948 and b.y >= 12 and b.y <= 588 and b.dx >= -10 and b.dx <= 10 and b.dy >= -10 and b.dy <= 10 and b.dy != 0
}

/// 检查从存储或编辑器恢复的整个状态。
pub fn (w: World) valid_state() -> Bool {
    if w.balls.is_empty() or w.balls.len() > 32 or w.paddle < 90 or w.paddle > 870 or w.phase < 0 or w.phase >= 1000000 {
        return false
    }
    for n in [w.tick, w.sequence, w.contacts, w.misses, w.skipped] {
        if n < 0 or n > 9000000000000000 {
            return false
        }
    }
    return w.flash >= 0 and w.flash <= 12 and w.balls.all(|b| valid(b))
}

/// 创建新局，拒绝无界场景。
pub fn start(balls: List[Body]) -> Result[World, Problem] {
    const w = World {
        balls: balls,
        paddle: 480,
        tick: 0,
        phase: 0,
        sequence: 0,
        paused: false,
        skipped: 0,
        contacts: 0,
        misses: 0,
        flash: 0,
    }
    if not w.valid_state() {
        return err(Problem.invalid)
    }
    return ok(w)
}

/// 一次并行计算的局部结果。
record Batch {
    balls: List[Body]
    contacts: I64
    misses: I64
}

fn integrate(balls: List[Body], paddle: I64, first: I64, end: I64) -> Batch {
    var out: List[Body] = []
    var contacts = 0
    var misses = 0
    for i in first..end {
        var b = balls[i]
        set b.x = b.x + b.dx
        if b.x < 12 or b.x > 948 {
            set b.dx = -b.dx
            if b.x < 12 {
                set b.x = 24 - b.x
            } else {
                set b.x = 1896 - b.x
            }
        }
        const last = b.y
        set b.y = b.y + b.dy
        if b.y < 12 {
            set b.y = 24 - b.y
            set b.dy = -b.dy
        } else if last <= 528 and b.y >= 528 and b.dy > 0 and b.x >= paddle - 90 and b.x <= paddle + 90 {
            set b.y = 1056 - b.y
            set b.dy = -b.dy
            set contacts = contacts + 1
        } else if b.y > 588 {
            set b.y = 12
            set misses = misses + 1
        }
        out.push(b)
    }
    return Batch { balls: out, contacts: contacts, misses: misses }
}

fn step(current: World, direction: I64) -> World {
    var w = current
    set w.paddle = w.paddle + (direction * 9)
    if w.paddle < 90 {
        set w.paddle = 90
    }
    if w.paddle > 870 {
        set w.paddle = 870
    }
    const mid = w.balls.len() / 2
    const parts = together {
        left: integrate(balls: w.balls, paddle: w.paddle, first: 0, end: mid)
        right: integrate(balls: w.balls, paddle: w.paddle, first: mid, end: w.balls.len())
    }
    set w.balls = parts.left.balls
    for b in parts.right.balls {
        w.balls.push(b)
    }
    const hits = parts.left.contacts + parts.right.contacts
    set w.contacts = w.contacts + hits
    set w.misses = w.misses + parts.left.misses + parts.right.misses
    set w.tick = w.tick + 1
    if hits > 0 {
        set w.flash = 12
    } else if w.flash > 0 {
        set w.flash = w.flash - 1
    }
    return w
}

/// 60 Hz。保留不足一步的余量，每次最多追赶八步，恢复时抛弃暂停间隔。
pub fn advance(current: World, input: Input) -> Result[World, Problem] {
    if not current.valid_state() or input.elapsed_us < 0 or input.elapsed_us > 86400000000 or input.direction < -1 or input.direction > 1 {
        return err(Problem.invalid)
    }
    if input.sequence != current.sequence + 1 {
        return err(Problem.sequence_gap)
    }
    var w = current
    set w.sequence = input.sequence
    set w.paused = input.paused
    if not current.paused and not input.paused {
        const elapsed = w.phase + (input.elapsed_us * 60)
        set w.phase = elapsed % 1000000
        var steps = elapsed / 1000000
        if steps > 8 {
            set w.skipped = w.skipped + (steps - 8)
            set steps = 8
        }
        for i in 0..steps {
            set w = step(current: w, direction: input.direction)
        }
    }
    if not w.valid_state() {
        return err(Problem.exhausted)
    }
    return ok(w)
}

/// 按顺序重放有限的一批输入。
pub fn replay(current: World, inputs: List[Input]) -> Result[World, Problem] {
    if inputs.len() > 600 or not current.valid_state() {
        return err(Problem.invalid)
    }
    var w = current
    for input in inputs {
        set w = advance(current: w, input: input)?
    }
    return ok(w)
}
