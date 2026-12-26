use serde_json::Value;
use std::time::Duration;
use x_agent::{Response, Tools};

pub const WAIT: Duration = Duration::from_secs(10);

pub fn invoke(tools: &Tools, name: &str, input: Value) -> Value {
    match tools
        .call_within(name, &input.to_string(), None, Some(WAIT))
        .unwrap_or_else(|err| panic!("{name}: {err}"))
    {
        Response::Value(v) => v,
        Response::Draft(d) => {
            let v = d.value().clone();
            d.permit().unwrap().commit().unwrap();
            v
        }
    }
}
