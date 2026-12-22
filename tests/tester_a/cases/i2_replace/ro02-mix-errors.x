// case: ro2-cannot-mix-or-dup-key
// stage: syntax
// expect: error X0032 @ 11
// expect: error X0032 @ 15
// expect: error X0032 @ 17
// expect: error X0032 @ 20

fn mix_tests() {
    const a = reweave {
        replace self with "a.xs"
        replace w with "b.xs"
    }
    const b = reweave {
        replace w with "a.xs"
        replace w with "b.xs"
    }
    const c = reweave {
        retire old_w
    }
    const d = reweave {
        insert "new.xs"
    }
    return a
}
