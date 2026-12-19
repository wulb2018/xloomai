// case: fire 和 compensate 成对出现
// stage: types
// expect: ok
fn shout(text: String) uses fire {
    log(text)
}

fn go() uses fire {
    fire shout(text: "hi") compensate shout(text: "bye")
}
