// expect: error X0160 @ 2
use app.secret

fn caller() -> I64 {
    return secret.hidden_value()
}
