/// 提供方分配的连接编号，不能由指针转换而来。
pub distinct Connection = I64

/// 语句编号在所属连接内唯一。连接代由提供方核验。
pub record Statement {
    owner: Connection
    serial: I64
}

/// 本示例仅操作私有内存库的固定语句。
pub choice Query {
    create
    begin
    commit
    rollback
    insert
    rows
    count
}

/// 输入值和已复制的结果列，空二进制与空值分开。
pub choice Cell {
    integer(value: I64)
    string(value: String)
    blob(value: Bytes)
    null
}

/// 一次 step 的结果。行数据的生存期独立于游标。
pub choice Step {
    row(cells: List[Cell])
    done
}

/// 必须在下一次原生调用之前保存错误。没有对应的 SQLite 码时用 none。
pub record Failure {
    stage: String
    rc: Option[I32]
    primary: Option[I32]
    extended: Option[I32]
    autocommit: Option[Bool]
}

/// 单一调用方独占的内存连接。close 回收残留子项，try_close 保留 busy 的现场。
pub interface Memory @1 {
    fn open() -> Result[Connection, Failure]
    fn prepare(id: Connection, query: Query) -> Result[Statement, Failure]
    fn bind(statement: Statement, index: I64, value: Cell) -> Result[Unit, Failure]
    fn step(statement: Statement) -> Result[Step, Failure]
    fn reset(statement: Statement) -> Result[Unit, Failure]
    fn clear(statement: Statement) -> Result[Unit, Failure]
    fn finalize(statement: Statement) -> Result[Unit, Failure]
    fn autocommit(id: Connection) -> Result[Bool, Failure]
    fn try_close(id: Connection) -> Result[Unit, Failure]
    fn close(id: Connection)
}

/// 事务观察点。
pub record State {
    count: I64
    autocommit: Bool
}

/// 成功和失败路径都在同一连接上运行。
pub record Report {
    states: List[State]
    duplicate: Failure
    finalized: Failure
    busy: List[Failure]
    rows: List[List[Cell]]
    total: I64
}

fn unexpected(stage: String) -> Failure {
    return Failure { stage: stage, rc: none, primary: none, extended: none, autocommit: none }
}

record Item {
    label: String
    payload: Option[Cell]
}

fn fixtures() -> List[Item] {
    return [
        Item { label: "hello", payload: some(Cell.blob(Bytes.of([65, 0, 255, 128]))) },
        Item { label: "中文", payload: some(Cell.blob("".bytes())) },
        Item { label: "unbound", payload: none },
        Item { label: "", payload: some(Cell.null) },
    ]
}

/// 对照事务状态与实际复制出的列，不从 NULL 推断原来的绑定方式。
pub fn (r: Report) verified() -> Bool {
    const counts: List[I64] = [0, 4, 4, 5, 4, 5, 4, 5]
    const automatic = [true, false, true, false, true, false, true, true]
    if r.states.len() != counts.len() or r.total != 5 or r.rows.len() != 5 {
        return false
    }
    var i = 0
    while i < counts.len() {
        if r.states[i].count != counts[i] or r.states[i].autocommit != automatic[i] {
            return false
        }
        set i = i + 1
    }
    const why = r.duplicate
    if why.stage != "step" or why.rc != some(19) or why.primary != some(19) or why.extended != some(
        2067,
    ) or why.autocommit != some(
        false,
    ) {
        return false
    }
    if r.finalized.stage != "finalize" or r.finalized.rc != some(19) or r.busy.len() != 2 {
        return false
    }
    for issue in r.busy {
        if issue.rc != some(5) or issue.stage != "close" {
            return false
        }
    }
    var values = fixtures()
    values.push(Item { label: "again", payload: some(Cell.blob(Bytes.of([0]))) })
    set i = 0
    for item in values {
        const expected = [
            Cell.integer(i + 1),
            Cell.string(item.label),
            item.payload.unwrap_or(Cell.null),
        ]
        if r.rows[i] != expected {
            return false
        }
        set i = i + 1
    }
    return true
}
