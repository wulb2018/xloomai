use std.gui
use std.window
use std.system

/// 两份独立的临时文本，不需要浏览器。
strand Notebook @1 {
    need desktop: gui.Native@1
    var left: Option[gui.Editor] = none
    var right: Option[gui.Editor] = none

    fn save(second: Bool, state: Option[gui.Editor]) {
        if second {
            set right = copy(state)
        } else {
            set left = copy(state)
        }
    }

    /// 打开其中一扇窗口，已打开时不重复创建。
    /// second: false 为第一扇，true 为第二扇
    tool open(second: Bool) -> Result[Bool, system.SystemErr] uses fire {
        if (second and right.is_some()) or (not second and left.is_some()) {
            return ok(false)
        }
        const size = window.Size { width: 720, height: 480, scale: 1000 }
        const title = match second {
            true => "文本 · 二"
            false => "文本 · 一"
        }
        const id = fire desktop.open(title: title, size: size)?
            compensate none
        const state = gui.editor(id: id, size: size, theme: gui.Theme.system_default) else {
            return ok(false)
        }
        const shown = fire desktop.present(state.frame())
            compensate none
        match shown {
            err(e) => {
                fire desktop.close(id)?
                    compensate none
                return err(e)
            }
            ok(_) => {}
        }
        save(second: second, state: some(state))
        return ok(true)
    }

    /// 每次至多等 16 毫秒，按窗口编号分发，两个窗口都关闭后返回 false。
    tool step() -> Result[Bool, system.SystemErr] uses fire {
        if left.is_none() and right.is_none() {
            return ok(false)
        }
        const event = desktop.next(16)? else {
            return ok(true)
        }
        for second in [false, true] {
            const slot = match second {
                true => right
                false => left
            }
            const existing = slot else {
                continue
            }
            if event.id != existing.window_state.id {
                continue
            }
            var current = existing
            const action = current.handle(event)
            if action == gui.Effect.ended {
                save(second: second, state: none)
                return ok(left.is_some() or right.is_some())
            }
            if action == gui.Effect.close {
                fire desktop.close(event.id)?
                    compensate none
            } else if action != gui.Effect.ignored {
                fire desktop.present(current.frame())?
                    compensate none
                if action != gui.Effect.redraw {
                    fire desktop.perform(id: event.id, revision: current.revision, effect: action)?
                        compensate none
                }
            }
            save(second: second, state: some(current))
            break
        }
        return ok(true)
    }
}
