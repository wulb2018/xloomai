use std.gui
use std.web
use std.window

/// Exercise published desktop contracts without a display or browser.
strand Offline @1 {
    /// Check temporary preedit, Unicode scalar position and duplicate delivery.
    /// id: Synthetic identifier for this editor.
    tool editor(id: window.WindowId) -> Bool {
        const initial = gui.editor(
            id: id,
            size: window.Size { width: 640, height: 480, scale: 1500 },
            theme: gui.Theme.high_contrast,
        ) else {
            return false
        }
        var e = initial
        const focus = e.handle(notice(id: id, n: 1, input: window.Input.focus(true)))
        const pre = e.handle(notice(id: id, n: 2, input: window.Input.composing("zhong")))
        if not e.value.is_empty() or e.window_state.composition != "zhong" {
            return false
        }
        const commit = notice(id: id, n: 3, input: window.Input.commit("中𠀀"))
        const accepted = e.handle(commit)
        const replay = e.handle(commit)
        return focus != gui.Effect.ended and pre == gui.Effect.redraw and accepted == gui.Effect.redraw and replay == gui.Effect.ignored and e.value == "中𠀀" and e.selection.caret == 2 and e.window_state.composition.is_empty()
    }

    /// Compare interleaved requests from two windows and a refreshed document.
    /// left: First synthetic document.
    /// right: Second synthetic document.
    tool pages(left: web.Document, right: web.Document) -> Bool {
        const a = source(left)
        const b = source(right)
        const first = web.connect(a) else {
            return false
        }
        const second = web.connect(b) else {
            return false
        }
        var one = first
        var two = second
        var child = a
        set child.main_frame = false
        var popup = a
        set popup.surface = web.Surface.external
        var denied = a
        set denied.allow_pick = false
        const pick = web.Message {
            version: 1,
            document: left,
            number: 1,
            action: "pick",
            payload: "",
            cancel: false,
        }
        var drop = pick
        set drop.action = "drop"
        if web.connect(child).is_some() or web.connect(popup).is_some() or one.receive(
            source: child,
            message: pick,
        ) != web.Decision.denied or one.receive(
            source: popup,
            message: pick,
        ) != web.Decision.denied or one.receive(
            source: denied,
            message: pick,
        ) != web.Decision.denied or one.receive(source: a, message: drop) != web.Decision.denied {
            return false
        }
        var other = pick
        set other.document = right
        if one.receive(source: a, message: pick) != web.Decision.pick or two.receive(
            source: b,
            message: other,
        ) != web.Decision.pick {
            return false
        }
        one.revoke()
        const fresh = source(web.Document { id: left.id, generation: left.generation + 1 })
        const next = web.connect(fresh) else {
            return false
        }
        var third = next
        const late = one.finish(source: a, number: 1, file: none)
        const stale = third.receive(source: fresh, message: pick)
        const crossed = two.finish(source: a, number: 1, file: none)
        const delivered = two.finish(source: b, number: 1, file: none)
        const duplicate = two.finish(source: b, number: 1, file: none)
        return not late and stale == web.Decision.denied and not crossed and delivered and not duplicate
    }
}

fn notice(id: window.WindowId, n: I64, input: window.Input) -> gui.Notice {
    return gui.Notice { id: id, sequence: n, revision: n, event: gui.Event.input(input) }
}

fn source(doc: web.Document) -> web.Source {
    return web.Source {
        document: doc,
        surface: web.Surface.application,
        main_frame: true,
        active: true,
        gesture: true,
        allow_pick: true,
    }
}
