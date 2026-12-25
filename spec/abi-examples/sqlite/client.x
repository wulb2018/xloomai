/// 在一个私有内存库中运行 186 的固定数据。依赖由使用方显式提供。
strand Example @1 {
    need db: Memory@1

    /// 发生其他错误时交由提供方清理所有子项，原始失败优先。
    tool sample() -> Result[Report, Failure] {
        const id = db.open()?
        const answer = run(id)
        if answer.is_err() {
            db.close(id)
        }
        const report = answer?
        if not report.verified() {
            return err(unexpected("report"))
        }
        return ok(report)
    }

    fn prepare(id: Connection, query: Query) -> Result[Statement, Failure] {
        const s = db.prepare(id: id, query: query)?
        if s.owner != id or s.serial <= 0 {
            return err(unexpected("owner"))
        }
        return ok(s)
    }

    fn execute(id: Connection, query: Query) -> Result[Unit, Failure] {
        const s = prepare(id: id, query: query)?
        const result = db.step(s)
        const cleaned = db.finalize(s)
        const value = result?
        if value != Step.done {
            return err(unexpected("execute"))
        }
        return cleaned
    }

    fn scalar(s: Statement) -> Result[I64, Failure] {
        const first = db.step(s)?
        const amount = match first {
            row(cells) => cells
            done => []
        }
        if amount.len() != 1 or db.step(s)? != Step.done {
            return err(unexpected("count"))
        }
        return match amount[0] {
            integer(n) => ok(n)
            _ => err(unexpected("type"))
        }
    }

    fn state(id: Connection) -> Result[State, Failure] {
        const s = prepare(id: id, query: Query.count)?
        const result = scalar(s)
        const cleaned = db.finalize(s)
        const n = result?
        cleaned?
        return ok(State { count: n, autocommit: db.autocommit(id)? })
    }

    fn write(s: Statement, item: Item) -> Result[Unit, Failure] {
        db.bind(statement: s, index: 1, value: Cell.string(item.label))?
        match item.payload {
            some(value) => {
                db.bind(statement: s, index: 2, value: value)?
            }
            none => {}
        }
        if db.step(s)? != Step.done {
            return err(unexpected("insert"))
        }
        return ok(())
    }

    fn batch(id: Connection) -> Result[Unit, Failure] {
        const s = prepare(id: id, query: Query.insert)?
        for item in fixtures() {
            write(s: s, item: item)?
            db.reset(s)?
            db.clear(s)?
        }
        return db.finalize(s)
    }

    fn insert(id: Connection, label: String, data: Bytes) -> Result[Unit, Failure] {
        const s = prepare(id: id, query: Query.insert)?
        const result = write(s: s, item: Item { label: label, payload: some(Cell.blob(data)) })
        const cleaned = db.finalize(s)
        result?
        return cleaned
    }

    fn busy_close(id: Connection) -> Result[Failure, Failure] {
        match db.try_close(id) {
            ok(_) => {
                return err(unexpected("premature close"))
            }
            err(why) => {
                if why.rc != some(5) {
                    return err(why)
                }
                return ok(why)
            }
        }
    }

    fn run(id: Connection) -> Result[Report, Failure] {
        var states: List[State] = []
        execute(id: id, query: Query.create)?
        states.push(state(id)?)
        execute(id: id, query: Query.begin)?
        batch(id)?
        states.push(state(id)?)
        execute(id: id, query: Query.commit)?
        states.push(state(id)?)
        execute(id: id, query: Query.begin)?
        insert(id: id, label: "rolled", data: "temporary".bytes())?
        states.push(state(id)?)
        execute(id: id, query: Query.rollback)?
        states.push(state(id)?)

        execute(id: id, query: Query.begin)?
        insert(id: id, label: "pending", data: "temporary".bytes())?
        const s = prepare(id: id, query: Query.insert)?
        const attempt = write(
            s: s,
            item: Item { label: "hello", payload: some(Cell.blob("duplicate".bytes())) },
        )
        const disposed = db.finalize(s)
        const failure = match attempt {
            err(why) => why
            ok(_) => unexpected("missing constraint")
        }
        if failure.stage != "step" or failure.rc != some(19) or failure.extended != some(2067) {
            return err(failure)
        }
        const cleanup = match disposed {
            err(why) => why
            ok(_) => unexpected("missing finalize error")
        }
        if cleanup.rc != some(19) {
            return err(cleanup)
        }
        states.push(state(id)?)
        execute(id: id, query: Query.rollback)?
        states.push(state(id)?)
        execute(id: id, query: Query.begin)?
        insert(id: id, label: "again", data: Bytes.of([0]))?
        execute(id: id, query: Query.commit)?
        states.push(state(id)?)

        const idle = prepare(id: id, query: Query.count)?
        const scan = prepare(id: id, query: Query.rows)?
        var rows: List[List[Cell]] = []
        var busy: List[Failure] = []
        while true {
            const next = db.step(scan)?
            match next {
                row(cells) => {
                    if rows.len() >= 5 {
                        return err(unexpected("extra rows"))
                    }
                    rows.push(cells)
                    if rows.len() == 1 {
                        busy.push(busy_close(id)?)
                    }
                }
                done => {
                    break
                }
            }
        }
        db.finalize(scan)?
        busy.push(busy_close(id)?)
        const total = scalar(idle)?
        db.finalize(idle)?
        db.try_close(id)?
        return ok(
            Report {
                states: states,
                duplicate: failure,
                finalized: cleanup,
                busy: busy,
                rows: rows,
                total: total,
            },
        )
    }
}
