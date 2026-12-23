// case: ro2-cannot-mix-or-dup-key
// stage: syntax
// expect: error X0032 @ 9
// expect: error X0032 @ 13

fn mix_tests() {
    const a = reweave {
        replace self with "a.xs"
        replace w with "b.xs"
    }
    const b = reweave {
        replace w with "a.xs"
        replace w with "b.xs"
    }
    return a
}
