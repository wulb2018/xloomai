use std.window
use std.system
use std.text

/// 由系统主题或用户明确选择。
pub choice Theme {
    system_default
    light
    dark
    high_contrast
}

/// 控件位置使用窗口内的逻辑单位。
pub record Rect {
    x: I64
    y: I64
    width: I64
    height: I64
}

/// 文字选区按 Unicode 标量计数，允许反向选择。
pub record Selection {
    anchor: I64
    caret: I64
}

/// 菜单命令和无障碍动作共用入口。
pub choice Command {
    select_all
    copy_text
    paste
    clear
    close
}

/// 可访问名称与正文分别提供。滚动区只保存逻辑行号。
pub choice Role {
    menu(items: List[Command])
    button(action: Command)
    editor(value: String, selection: Selection, composing: String)
    lines(items: List[String], first: I64)
    label(value: String)
}

/// 编号在同一窗口内稳定，按编号导航，预览不参与 Tab 循环。
pub record Control {
    id: I64
    name: String
    bounds: Rect
    role: Role
    enabled: Bool
}

/// 一个原生窗口的一次完整提交。
pub record Frame {
    id: window.WindowId
    revision: I64
    theme: Theme
    focus: I64
    controls: List[Control]
}

/// 仅在所属窗口有焦点时发出剪贴板请求。
pub choice Effect {
    redraw
    copy_text(value: String)
    read_text
    confirm_close
    close
    ended
    ignored
}

/// 平台控件、键鼠和对话框统一排队。
pub choice Event {
    input(value: window.Input)
    select(range: Selection)
    invoke(action: Command)
    scroll(first: I64)
    pasted(value: String)
    answer(discard: Bool)
}

/// 同一窗口的所有事件共享递增序号。异步答复绑定发起帧。
pub record Notice {
    id: window.WindowId
    sequence: I64
    revision: I64
    event: Event
}

/// 原生事件循环。所有系统操作切回所属 UI 线程。
pub interface Native @1 {
    fn open(title: String, size: window.Size) -> Result[window.WindowId, system.SystemErr] uses fire
    fn next(timeout_ms: I64) -> Result[Option[Notice], system.SystemErr]
    fn present(frame: Frame) -> Result[Unit, system.SystemErr] uses fire
    fn perform(
        id: window.WindowId,
        revision: I64,
        effect: Effect,
    ) -> Result[Unit, system.SystemErr] uses fire
    fn close(id: window.WindowId) -> Result[Unit, system.SystemErr] uses fire
}

/// 文字工具的窗口状态。每个窗口独立保存，禁止跨窗口沿用答复。
pub record Editor {
    window_state: window.View
    theme: Theme
    focus: I64
    revision: I64
    value: String
    selection: Selection
    first: I64
    dirty: Bool
    pasting: Bool
    asking: Bool
}

/// 初始焦点在编辑区。
pub fn editor(id: window.WindowId, size: window.Size, theme: Theme) -> Option[Editor] {
    const v = window.begin(id: id, size: size) else {
        return none
    }
    return some(Editor {
        window_state: v,
        theme: theme,
        focus: 1,
        revision: 1,
        value: "",
        selection: Selection { anchor: 0, caret: 0 },
        first: 0,
        dirty: false,
        pasting: false,
        asking: false,
    })
}

fn (s: Selection) low() -> I64 {
    if s.anchor < s.caret {
        return s.anchor
    }
    return s.caret
}

fn (s: Selection) high() -> I64 {
    if s.anchor > s.caret {
        return s.anchor
    }
    return s.caret
}

fn (var e: Editor) insert(value: String) -> Effect {
    const a = e.selection.low()
    const b = e.selection.high()
    const size = e.value.chars().len()
    if a < 0 or b > size or value.bytes().len() > 65536 {
        return Effect.ignored
    }
    const prefix = text.slice(s: e.value, start: 0, end: a)
    const suffix = text.slice(s: e.value, start: b, end: size)
    const updated = "\{prefix}\{value}\{suffix}"
    if updated.bytes().len() > 65536 {
        return Effect.ignored
    }
    const offset = a + value.chars().len()
    set e.selection = Selection { anchor: offset, caret: offset }
    set e.value = updated
    set e.first = 0
    set e.dirty = true
    return Effect.redraw
}

/// 在有限空间里优先显示编辑区。菜单、按钮和预览在尺寸足够时出现。
pub fn (e: Editor) frame() -> Frame {
    const w = e.window_state.size.width
    const h = e.window_state.size.height
    var controls: List[Control] = []
    var top = 0
    var width = w
    if h >= 96 and w >= 160 {
        controls.push(Control {
            id: 2,
            name: "Edit",
            bounds: Rect { x: 0, y: 0, width: w - 80, height: 32 },
            role: Role.menu(
                [
                    Command.select_all,
                    Command.copy_text,
                    Command.paste,
                    Command.clear,
                    Command.close,
                ],
            ),
            enabled: true,
        })
        controls.push(Control {
            id: 3,
            name: "Clear",
            bounds: Rect { x: w - 80, y: 0, width: 80, height: 32 },
            role: Role.button(Command.clear),
            enabled: true,
        })
        set top = 32
        if w >= 480 {
            set width = w * 2 / 3
        }
    }
    controls.push(Control {
        id: 1,
        name: "Text",
        bounds: Rect { x: 0, y: top, width: width, height: h - top },
        role: Role.editor(
            value: e.value,
            selection: e.selection,
            composing: e.window_state.composition,
        ),
        enabled: true,
    })
    if width < w {
        controls.push(Control {
            id: 4,
            name: "Line preview",
            bounds: Rect { x: width, y: top, width: w - width, height: h - top },
            role: Role.lines(items: text.lines(e.value), first: e.first),
            enabled: true,
        })
    }
    return Frame {
        id: e.window_state.id,
        revision: e.revision,
        theme: e.theme,
        focus: e.focus,
        controls: controls,
    }
}

fn (var e: Editor) request_close() -> Effect {
    set e.window_state.composition = ""
    set e.pasting = false
    if e.dirty {
        set e.asking = true
        return Effect.confirm_close
    }
    set e.window_state.closing = true
    return Effect.close
}

fn (var e: Editor) command(action: Command) -> Effect {
    const n = e.value.chars().len()
    match action {
        select_all => {
            set e.focus = 1
            set e.selection = Selection { anchor: 0, caret: n }
            return Effect.redraw
        }
        copy_text => {
            const a = e.selection.low()
            const b = e.selection.high()
            if a < 0 or b > n or a == b {
                return Effect.ignored
            }
            return Effect.copy_text(text.slice(s: e.value, start: a, end: b))
        }
        paste => {
            set e.focus = 1
            set e.pasting = true
            return Effect.read_text
        }
        clear => {
            set e.focus = 1
            set e.selection = Selection { anchor: 0, caret: n }
            return e.insert("")
        }
        close => {
            return e.request_close()
        }
    }
}

fn (var e: Editor) input(value: window.Input, sequence: I64) -> Effect {
    match value {
        composing(_) => {
            if e.focus != 1 {
                return Effect.ignored
            }
        }
        _ => {}
    }
    if value == window.Input.close_requested {
        if e.asking {
            return Effect.ignored
        }
        return e.request_close()
    }
    const composing = not e.window_state.composition.is_empty()
    match e.window_state.receive(
        window.Message { id: e.window_state.id, sequence: sequence, input: value },
    ) {
        ignored => {
            return Effect.ignored
        }
        ended => {
            set e.asking = false
            return Effect.ended
        }
        submit(body) => {
            if e.focus != 1 {
                return Effect.ignored
            }
            const edited = e.insert(body)
            if edited != Effect.ignored {
                return edited
            }
            return Effect.redraw
        }
        _ => {}
    }
    match value {
        resized(size) => {
            if size.width < 160 or size.height < 96 {
                set e.focus = 1
            }
        }
        key(name, down, repeated) => {
            if composing or not down or repeated {
                return Effect.ignored
            }
            if name == "Tab" and e.window_state.size.width >= 160 and e.window_state.size.height >= 96 {
                set e.focus = match e.focus {
                    1 => 2
                    2 => 3
                    _ => 1
                }
            }
            if name == "Enter" and e.focus == 3 {
                return e.command(Command.clear)
            }
            if name == "Ctrl+A" {
                return e.command(Command.select_all)
            }
            if name == "Ctrl+C" {
                return e.command(Command.copy_text)
            }
            if name == "Ctrl+V" {
                return e.command(Command.paste)
            }
        }
        pointer(x, y, primary) => {
            if not primary or not e.window_state.focused or composing {
                return Effect.ignored
            }
            for control in e.frame().controls {
                const b = control.bounds
                if x >= b.x and y >= b.y and x < b.x + b.width and y < b.y + b.height {
                    if control.id != 4 {
                        set e.focus = control.id
                    }
                    if control.id == 3 {
                        return e.command(Command.clear)
                    }
                }
            }
        }
        _ => {}
    }
    return Effect.redraw
}

/// 过滤旧窗口和旧答复。普通输入按队列序号消费，同帧可包含多条按键。
pub fn (var e: Editor) handle(notice: Notice) -> Effect {
    if notice.id != e.window_state.id or e.window_state.closed or notice.sequence <= e.window_state.sequence or e.revision == 9223372036854775807 {
        return Effect.ignored
    }
    const result = e.dispatch(notice)
    set e.window_state.sequence = notice.sequence
    if result != Effect.ignored and result != Effect.ended {
        set e.revision = e.revision + 1
        if result != Effect.read_text {
            set e.pasting = false
        }
    }
    return result
}

fn (var e: Editor) dispatch(notice: Notice) -> Effect {
    if notice.event == Event.input(window.Input.closed) {
        return e.input(value: window.Input.closed, sequence: notice.sequence)
    }
    if e.window_state.closing {
        return Effect.ignored
    }
    if e.asking {
        match notice.event {
            answer(discard) => {
                if notice.revision != e.revision {
                    return Effect.ignored
                }
                set e.asking = false
                if discard {
                    set e.window_state.closing = true
                    return Effect.close
                }
                return Effect.redraw
            }
            input(value) => {
                match value {
                    focus(active) => {
                        set e.window_state.focused = active
                    }
                    resized(size) => {
                        if size.valid() {
                            set e.window_state.size = size
                            if size.width < 160 or size.height < 96 {
                                set e.focus = 1
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        return Effect.ignored
    }
    match notice.event {
        input(value) => {
            return e.input(value: value, sequence: notice.sequence)
        }
        _ => {}
    }
    if not e.window_state.focused or not e.window_state.composition.is_empty() or notice.revision != e.revision {
        return Effect.ignored
    }
    match notice.event {
        select(range) => {
            if range.low() < 0 or range.high() > e.value.chars().len() {
                return Effect.ignored
            }
            set e.focus = 1
            set e.selection = range
        }
        invoke(action) => {
            return e.command(action)
        }
        scroll(first) => {
            if first < 0 or first >= text.lines(e.value).len() {
                return Effect.ignored
            }
            set e.first = first
        }
        pasted(body) => {
            if not e.pasting or e.focus != 1 {
                return Effect.ignored
            }
            set e.pasting = false
            return e.insert(body)
        }
        _ => {
            return Effect.ignored
        }
    }
    return Effect.redraw
}
