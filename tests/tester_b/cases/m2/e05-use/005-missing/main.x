// expect: error X0160 @ 2
use app.missing

fn caller() -> I64 {
    return missing.answer()
}
