// 只模拟示例涉及的固定语句，没有 SQL 解析器，不访问文件或本机库。
record Cursor {
    id: Statement
    query: Query
    label: Option[String]
    payload: Cell
    at: I64
    ended: Bool
    failed: Bool
}

record Entry {
    label: String
    payload: Cell
}

/// 单连接离线提供方。每次重开分配新代，未释放子项阻止 try_close。
strand Model @1 {
    /// 私有、非持久的事务。
    give db: Memory@1
    var generation: I64 = 0
    var active: Bool = false
    var created: Bool = false
    var serial: I64 = 0
    var statements: List[Cursor] = []
    var rows: List[Entry] = []
    var base: Option[I64] = none

    weave {
        provide db = self
    }

    fn valid(id: Connection) -> Bool {
        return active and id == Connection(generation)
    }

    fn open() -> Result[Connection, Failure] {
        if active or generation == 9223372036854775807 {
            return err(unexpected("open"))
        }
        set generation = generation + 1
        set active = true
        set serial = 0
        return ok(Connection(generation))
    }

    fn prepare(id: Connection, query: Query) -> Result[Statement, Failure] {
        if not valid(id) or serial == 9223372036854775807 or statements.len() >= 64 {
            return err(unexpected("prepare"))
        }
        const key = Statement { owner: id, serial: serial + 1 }
        statements.push(
            copy(
                Cursor {
                    id: key,
                    query: query,
                    label: none,
                    payload: Cell.null,
                    at: 0,
                    ended: false,
                    failed: false,
                },
            ),
        )
        set serial = serial + 1
        return ok(key)
    }

    fn find(s: Statement) -> Result[I64, Failure] {
        if valid(s.owner) {
            var i = 0
            while i < statements.len() {
                if statements[i].id == s {
                    return ok(i)
                }
                set i = i + 1
            }
        }
        return err(unexpected("statement"))
    }

    fn bind(statement: Statement, index: I64, value: Cell) -> Result[Unit, Failure] {
        const i = find(statement)?
        if statements[i].query != Query.insert or statements[i].ended {
            return err(unexpected("bind"))
        }
        match value {
            string(label) => {
                if index != 1 {
                    return err(unexpected("label"))
                }
                set statements[i].label = copy(some(label))
            }
            integer(_) => {
                return err(unexpected("integer"))
            }
            _ => {
                if index != 2 {
                    return err(unexpected("payload"))
                }
                set statements[i].payload = copy(value)
            }
        }
        return ok(())
    }

    fn constraint(stage: String) -> Failure {
        if stage != "step" {
            return Failure {
                stage: stage,
                rc: some(19),
                primary: none,
                extended: none,
                autocommit: none,
            }
        }
        return Failure {
            stage: stage,
            rc: some(19),
            primary: some(19),
            extended: some(2067),
            autocommit: some(base.is_none()),
        }
    }

    fn step(statement: Statement) -> Result[Step, Failure] {
        const i = find(statement)?
        if statements[i].ended {
            return err(unexpected("reset required"))
        }
        const at = statements[i].at
        set statements[i].ended = true
        match statements[i].query {
            create => {
                if created or base.is_some() {
                    return err(unexpected("create"))
                }
                set created = true
            }
            begin => {
                if base.is_some() {
                    return err(unexpected("begin"))
                }
                set base = some(rows.len())
            }
            commit => {
                if base.is_none() {
                    return err(unexpected("commit"))
                }
                set base = none
            }
            rollback => {
                const first = base else {
                    return err(unexpected("rollback"))
                }
                while rows.len() > first {
                    rows.remove(rows.len() - 1)
                }
                set base = none
            }
            insert => {
                const label = statements[i].label else {
                    return err(unexpected("unbound label"))
                }
                if not created or rows.len() >= 1024 {
                    return err(unexpected("insert"))
                }
                for entry in rows {
                    if entry.label == label {
                        set statements[i].failed = true
                        return err(constraint("step"))
                    }
                }
                rows.push(copy(Entry { label: label, payload: statements[i].payload }))
            }
            count => {
                if not created {
                    return err(unexpected("count"))
                }
                if at == 0 {
                    set statements[i].at = 1
                    set statements[i].ended = false
                    return ok(Step.row([Cell.integer(rows.len())]))
                }
            }
            rows => {
                if not created {
                    return err(unexpected("rows"))
                }
                if at < rows.len() {
                    set statements[i].at = at + 1
                    set statements[i].ended = false
                    return ok(
                        Step.row(
                            [Cell.integer(at + 1), Cell.string(rows[at].label), rows[at].payload],
                        ),
                    )
                }
            }
        }
        return ok(Step.done)
    }

    fn reset(statement: Statement) -> Result[Unit, Failure] {
        const i = find(statement)?
        const failed = statements[i].failed
        set statements[i].at = 0
        set statements[i].ended = false
        set statements[i].failed = false
        if failed {
            return err(constraint("reset"))
        }
        return ok(())
    }

    fn clear(statement: Statement) -> Result[Unit, Failure] {
        const i = find(statement)?
        set statements[i].label = none
        set statements[i].payload = copy(Cell.null)
        return ok(())
    }

    fn finalize(statement: Statement) -> Result[Unit, Failure] {
        const i = find(statement)?
        const failed = statements[i].failed
        statements.remove(i)
        if failed {
            return err(constraint("finalize"))
        }
        return ok(())
    }

    fn autocommit(id: Connection) -> Result[Bool, Failure] {
        if not valid(id) {
            return err(unexpected("autocommit"))
        }
        return ok(base.is_none())
    }

    fn try_close(id: Connection) -> Result[Unit, Failure] {
        if not valid(id) {
            return err(unexpected("close"))
        }
        if not statements.is_empty() {
            return err(
                Failure {
                    stage: "close",
                    rc: some(5),
                    primary: some(5),
                    extended: some(5),
                    autocommit: some(base.is_none()),
                },
            )
        }
        close(id)
        return ok(())
    }

    fn close(id: Connection) {
        if valid(id) {
            set statements = copy([])
            set rows = copy([])
            set base = none
            set created = false
            set active = false
        }
    }
}
