use pulse
use pulse.stage
use std.graphics
use std.gui
use std.json
use std.window
use std.system
use std.time
use std.upgrade

/// 场景文件只保存可重建的值。焦点索引从 0 开始。
pub record Scene {
    version: I64
    colors: List[I64]
    selected: I64
    world: pulse.World
}

fn initial() -> Scene {
    const balls = [
        pulse.Body { x: 480, y: 216, dx: 4, dy: 5 },
        pulse.Body { x: 720, y: 420, dx: -2, dy: -3 },
    ]
    const world = pulse.start(balls) else {
        fail("默认场景错误")
    }
    return Scene { version: 1, colors: [1113325311, 1935669247], selected: 0, world: world }
}

fn read(source: String) -> Option[Scene] {
    if source.bytes().len() > 65536 {
        return none
    }
    const scene = json.decode_strict[Scene](source) else {
        return none
    }
    if scene.version != 1 or not scene.world.valid_state() or scene.selected < 0 or scene.selected >= scene.world.balls.len() {
        return none
    }
    if stage.load(generation: 1, colors: scene.colors, hit: Bytes.of([0, 0])).is_none() {
        return none
    }
    return some(scene)
}

fn preview(scene: Scene, size: window.Size, number: I64) -> Option[graphics.Frame] {
    const theme = stage.load(generation: 1, colors: scene.colors, hit: stage.tone()) else {
        return none
    }
    return stage.draw(world: scene.world, theme: theme, size: size, number: number)
}

// 原生控件使用字符网格，图形消费者可直接获取同一时刻的三角形。
fn panel(editor: gui.Editor, scene: Scene, accepted: Bool) -> gui.Frame {
    var frame = editor.frame()
    const w = scene.world
    const active = w.balls[scene.selected]
    var rows = [
        "光轨   ·   \{w.tick}",
        "选中 \{scene.selected}   (\{active.x}, \{active.y})",
        "速度 \{active.dx}, \{active.dy}   命中 \{w.contacts}",
    ]
    if not accepted {
        rows.push("草稿无效，仍预览上次有效场景")
    }
    for y in 0..16 {
        var line = ""
        for x in 0..24 {
            var ch = "·"
            if y == 14 and (x * 40) + 20 >= w.paddle - 90 and (x * 40) + 20 <= w.paddle + 90 {
                set ch = "━"
            }
            for b in w.balls {
                if b.x / 40 == x and (b.y * 16) / 600 == y {
                    set ch = "○"
                }
            }
            if active.x / 40 == x and (active.y * 16) / 600 == y {
                set ch = "●"
            }
            set line = "\{line}\{ch}"
        }
        rows.push(line)
    }
    var controls: List[gui.Control] = []
    for control in frame.controls {
        var item = control
        if item.id == 4 {
            set item.name = "实时场景"
            set item.role = gui.Role.lines(items: rows, first: 0)
        }
        controls.push(item)
    }
    set frame.controls = controls
    return frame
}

/// 以可读 JSON 编辑场景。窗口关闭后仍可无头操作。
strand Studio @1 {
    need desktop: gui.Native@1
    keep saved: String = ""

    fn current() -> Scene {
        return read(saved).unwrap_or(initial())
    }

    /// 导出完整状态。由调用方选择保存位置。
    tool export_scene() -> String {
        return json.pretty(current())
    }

    /// 装入前校验全部对象和资源，失败时保留旧场景。
    tool import_scene(source: String) -> Bool {
        const next = read(source) else {
            return false
        }
        set saved = copy(json.encode(next))
        return true
    }

    /// 从当前状态推进一组输入。
    tool play(inputs: List[pulse.Input]) -> Option[Scene] {
        var scene = current()
        const next = pulse.replay(current: scene.world, inputs: inputs) else {
            return none
        }
        set scene.world = next
        set saved = copy(json.encode(scene))
        return some(scene)
    }

    /// 取得和编辑器一致的实时绘制命令。
    tool viewport(number: I64) -> Option[graphics.Frame] {
        return preview(
            scene: current(),
            size: window.Size { width: 960, height: 600, scale: 1000 },
            number: number,
        )
    }

    /// 只有没有活动窗口、帧和外部资源时才登记逻辑替换。
    tool replace_logic(path: String) -> Result[Bool, upgrade.Refused] uses reweave {
        reweave {
            replace self with path
        }?
        return ok(true)
    }

    /// 查询上次换线的失败原因。
    tool last_failure() -> Option[String] {
        return upgrade.last_failure()
    }

    /// 打开一次有界编辑会话。文本有效时接纳新版本并更新预览。
    tool edit(frames: I64 in 1..=3600) -> Result[Bool, system.SystemErr] uses fire {
        hold {
            const done = fire session(frames)
                compensate none
            return done
        }
    }

    fn session(frames: I64) -> Result[Bool, system.SystemErr] uses fire {
        const size = window.Size { width: 1080, height: 720, scale: 1000 }
        const id = fire desktop.open(title: "Pulse · 场景", size: size)?
            compensate none
        const init = gui.editor(id: id, size: size, theme: gui.Theme.dark) else {
            fire desktop.close(id)?
                compensate none
            return ok(false)
        }
        var editor = init
        var scene = current()
        set editor.value = json.pretty(scene)
        var accepted = true
        var last = time.to_ns(time.monotonic())
        const first = fire desktop.present(panel(editor: editor, scene: scene, accepted: accepted))
            compensate none
        match first {
            ok(_) => {}
            err(why) => {
                fire desktop.close(id)?
                    compensate none
                return err(why)
            }
        }
        for i in 0..frames {
            const revision = editor.revision
            var effect = gui.Effect.ignored
            const notice = desktop.next(16) else |why| {
                fire desktop.close(id)?
                    compensate none
                return err(why)
            }
            match notice {
                none => {}
                some(event) => {
                    const old = editor.value
                    const action = editor.handle(event)
                    if action == gui.Effect.ended {
                        return ok(true)
                    }
                    if action == gui.Effect.close {
                        break
                    }
                    if editor.value != old {
                        const candidate = read(editor.value)
                        set accepted = candidate.is_some()
                        match candidate {
                            none => {}
                            some(updated) => {
                                set scene = updated
                                set editor.dirty = false
                            }
                        }
                    }
                    set effect = action
                }
            }
            const now = time.to_ns(time.monotonic())
            if editor.revision == revision and (editor.asking or editor.pasting) {
                set last = now
                continue
            }
            if editor.revision == revision {
                set editor.revision = revision + 1
            }
            const step = pulse.Input {
                sequence: scene.world.sequence + 1,
                elapsed_us: (now - last) / 1000,
                direction: 0,
                paused: scene.world.paused,
            }
            set last = now
            const advanced = pulse.advance(current: scene.world, input: step) else {
                break
            }
            set scene.world = advanced
            set saved = copy(json.encode(scene))
            const shown = fire desktop.present(
                panel(editor: editor, scene: scene, accepted: accepted),
            )
                compensate none
            match shown {
                ok(_) => {}
                err(why) => {
                    fire desktop.close(id)?
                        compensate none
                    return err(why)
                }
            }
            if effect != gui.Effect.ignored and effect != gui.Effect.redraw {
                const acted = fire desktop.perform(
                    id: id,
                    revision: editor.revision,
                    effect: effect,
                )
                    compensate none
                match acted {
                    ok(_) => {}
                    err(why) => {
                        fire desktop.close(id)?
                            compensate none
                        return err(why)
                    }
                }
            }
        }
        fire desktop.close(id)?
            compensate none
        return ok(true)
    }
}
