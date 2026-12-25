//! Replay successful observations directly through Tools, without the C adapter.
use std::io::{self, BufRead};
use std::path::Path;
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::Runtime;

fn main() {
    let path = Path::new(env!("X180_GOOD"));
    assert_eq!(
        std::fs::read(path).unwrap(),
        include_bytes!(env!("X180_GOOD")).as_slice()
    );
    // Independent runtimes, even when the same strand name is active twice.
    let instances = [(); 3].map(|_| {
        let rt = Runtime::new().unwrap();
        let id = rt.weave(path).unwrap();
        (rt, id)
    });
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        let [slot, op, arg] = fields.as_slice() else {
            panic!("input")
        };
        let index = match *slot {
            "A" => 0,
            "B" => 1,
            "C" => 2,
            _ => panic!("slot"),
        };
        let (rt, id) = &instances[index];
        let tools = Tools::bind(rt, *id).unwrap();
        let args = match *op {
            "change" => serde_json::json!({"delta":arg.parse::<i64>().unwrap()}),
            "current" => serde_json::json!({}),
            _ => panic!("tool"),
        };
        let Response::Value(value) = tools
            .call_within(op, &args.to_string(), None, Some(Duration::from_secs(3)))
            .unwrap()
        else {
            panic!("draft")
        };
        println!("{}", value.as_i64().unwrap());
    }
    for (rt, id) in instances {
        rt.unweave(id);
        assert_eq!(rt.strand_count(), 0);
        assert_eq!(rt.live_region_bytes(), 0);
        assert!(!rt.has_pending());
    }
}
