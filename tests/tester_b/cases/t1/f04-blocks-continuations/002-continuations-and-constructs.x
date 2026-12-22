// case: 002-continuations-and-constructs
// stage: fmt
// expect: ok

/// compensate、after quiet、多行字符串与各类语法构造。
membrane Eng @1 {
    from shared "demo"
    field fps: F32 at 0 read
}

strand Full @1 {
    need eng: Eng@1
    need opt: Api@1 optional

    weave {
        const doc =
            \\line one   
            \\line	two
        const msg = send(
            body:
                \\hello
                \\world
        )
        trial {
            const r = together {
                a: work_a()
                b: work_b()
            }
            const r2 = together for item in items limit 2 {
                work_c(x: item)
            }
        } otherwise {
            log("revert")
        }
        during opt {
            during eng {
                log("nested")
            }
        }
        reweave {
            retire old_s
        }
    }

    fn run() -> Unit uses fire {
        fire mail.send(to: "a") compensate mail.recall(id: it) after quiet
    }
}
