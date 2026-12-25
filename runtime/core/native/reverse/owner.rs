//! Static 174 producer, owner-thread X invocation.
use std::{ffi::c_void, path::Path};
use x_agent::{Response, Tools};
use x_runtime::{
    callbacks::{notify, End, Reject},
    Runtime,
};

type Notify = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32;
#[link(name = "producer", kind = "static")]
extern "C" {
    fn abi_start(f: Notify, context: *mut c_void) -> *mut c_void;
    fn abi_post(w: *mut c_void, marker: u8) -> i32;
    fn abi_take(w: *mut c_void) -> i32;
    fn abi_join(w: *mut c_void) -> i32;
}

fn main() {
    let rt = Runtime::new().unwrap();
    let id = rt.weave(Path::new(env!("GOOD"))).unwrap();
    let mut owner = rt.subscribe_callback(id, "change", 1).unwrap();
    let ticket = owner.pin(());
    // SAFETY: the linked producer is static. Serialize each command through
    // its acknowledgement, and keep the context pinned through thread exit.
    unsafe {
        let w = abi_start(notify, ticket.context());
        assert!(!w.is_null());
        let send = |marker| {
            assert_eq!(abi_post(w, marker), 1);
            abi_take(w)
        };
        println!("queued={} overflow={}", send(7), send(8));
        let result = owner
            .consume(|bytes| {
                let tools = Tools::bind(&rt, id).unwrap();
                let args = format!(r#"{{"delta":{}}}"#, bytes[0]);
                let Response::Value(v) = tools
                    .call_within(
                        "change",
                        &args,
                        None,
                        Some(std::time::Duration::from_secs(3)),
                    )
                    .unwrap()
                else {
                    panic!()
                };
                println!("packet={bytes:?}");
                v
            })
            .unwrap();
        println!("X result={result:?}");
        let mut next = rt.subscribe_callback(id, "change", 1).unwrap();
        owner.stop_requests().recv().unwrap();
        let late = send(9);
        println!("late={late} end={:?}", owner.take_end());
        assert_eq!(late, Reject::Closed as i32);
        assert_eq!(abi_post(w, 0), 1);
        assert_eq!(abi_join(w), 1);
        ticket.joined();
        let sender = next.producer();
        sender.post(&[10]).unwrap();
        let mut replacement = None;
        let result = next.consume(|_| {
            replacement = Some(rt.reweave(id, Path::new(env!("GOOD"))).unwrap());
        });
        println!(
            "reweave return={result:?} end={:?} repeat={:?}",
            next.take_end(),
            next.take_end()
        );
        let new_id = replacement.unwrap();
        let mut fresh = rt.subscribe_callback(new_id, "change", 1).unwrap();
        println!(
            "old={:?} fresh={:?}",
            sender.post(&[11]),
            fresh.consume(|_| ())
        );
        let done = fresh.producer();
        done.post(&[12]).unwrap();
        done.finish(End::Completed);
        println!("last={:?}", fresh.consume(|p| p[0]));
        rt.unweave(new_id);
        println!(
            "terminal={:?} repeat={:?}",
            fresh.take_end(),
            fresh.take_end()
        );
    }
}
