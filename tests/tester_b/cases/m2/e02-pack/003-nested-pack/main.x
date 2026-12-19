// expect: error X0160 @ 2
use app.vendor

fn caller() -> I64 {
    return vendor.supplied()
}
