"""L04 supplemental metadata-only probes. Never call a referenced function."""
import json
from pathlib import Path
import sys
import subprocess

from methods import HERE, WIN, LINUX, sha
from paths import verify

GENERIC = set("Ready ManuallyDrop Mutex OnceLock PoisonError RwLock RwLockWriteGuard Weak "
              "Receiver Sender SyncSender JoinHandle ScopedJoinHandle LazyLock".split())


def reference(path, role):
    owner, name = path.rsplit("::", 1)
    ty = owner.split("::")[-1]
    param = ""
    args = ""
    if ty in GENERIC:
        param = "u8"
    if ty == "DropGuard":
        param = "u8, fn(u8)"
    if ty == "NonNull":
        param = "[u8]" if name in ("len", "is_empty", "slice_from_raw_parts") else "u8"
        if name == "map_addr":
            return "|p: std::ptr::NonNull<u8>| p.map_addr(|x| x)"
        args = "u32" if name == "cast" or name.startswith("byte_offset_from") else ""
    if ty == "Poll":
        param = "Result<u8,u8>" if name in ("map_ok", "map_err") else "u8"
        if name.startswith("map"):
            args = "u8,fn(u8)->u8"
    if ty == "Pin":
        param = {"static_mut":"&'static mut u8", "static_ref":"&'static u8",
                 "get_ref":"&u8", "map_unchecked":"&u8",
                 "as_deref_mut":"&mut std::pin::Pin<Box<u8>>"}.get(name, "&mut u8")
        args = {"map_unchecked":"u8,fn(&u8)->&u8", "map_unchecked_mut":"u8,fn(&mut u8)->&mut u8"}.get(name, "")
    if ty == "Arc":
        if name == "map":
            return "|a: std::sync::Arc<u8>| std::sync::Arc::map(a, |x| *x)"
        param = {"assume_init":"std::mem::MaybeUninit<u8>", "downcast":"dyn std::any::Any+Send+Sync",
                 "new_zeroed_slice":"[u8]", "new_uninit_slice":"[u8]"}.get(name, "u8")
        args = {"new_cyclic":"fn(&std::sync::Weak<u8>)->u8","downcast":"u8"}.get(name,"")
    if ty == "Layout" and name in ("array", "new", "for_value", "for_value_raw"):
        args = "u8"
    if ty == "Condvar" and name.startswith("wait"):
        args = "u8,fn(&mut u8)->bool" if name.endswith("while") else "u8"
    if ty == "Once":
        args = {"call_once":"fn()", "call_once_force":"fn(&std::sync::OnceState)"}.get(name,"")
    if ty == "OnceLock" and name == "get_or_init":
        args = "fn()->u8"
    if ty in ("Builder","Scope") and name.startswith("spawn"):
        args = "fn()->u8,u8"
    if ty == "LocalKey":
        if name == "update":
            return "|k: &'static std::thread::LocalKey<std::cell::Cell<u8>>| k.update(|x| x)"
        param = "std::cell::RefCell<u8>" if "borrow" in name else "std::cell::Cell<u8>"
        args = {"with":"fn(&std::cell::Cell<u8>),()", "try_with":"fn(&std::cell::Cell<u8>),()",
                "with_borrow":"fn(&u8),()", "with_borrow_mut":"fn(&mut u8),()"}.get(name, "")
    if ty in ("UnixDatagram","UnixStream","UnixListener","SocketAddr") and name in (
            "bind", "connect", "send_to", "from_pathname"):
        args = "&str"
    if ty == "Error" and (name.startswith("downcast") or name == "is"):
        return f"<dyn std::error::Error>::{name}::<std::io::Error>"
    if role == "associatedtype":
        return "{ fn check<T: "+owner+">() { let _: Option<T::"+name+"> = None; } }"
    if role in ("required", "provided"):
        if name == "from_abstract_name":
            name += "::<&[u8]>"
        return "{ fn check<T: "+owner+">() { let _ = T::"+name+"; } }"
    return owner + ("::<"+param+">" if param else "") + "::" + name + ("::<"+args+">" if args else "")


def main(archive):
    raw = (HERE / "extensions.json").read_bytes().replace(b"\r\n", b"\n")
    inventory = json.loads(raw)
    if inventory["compiler"] not in subprocess.check_output(["rustc","-vV"], text=True):
        raise ValueError("compiler")
    owners = {r[0]: r[-1] for r in inventory["imports"]}
    report = {}
    keys = {}
    for path, _, role, _, _ in inventory["documentation_only"]:
        available = owners[path.rsplit("::",1)[0]]
        prefix = {("ok","ok"):"", ("ok","E0433"):"std::os::windows::"}.get(tuple(available))
        if prefix is None:
            if available[1] != "ok" or available[0] == "ok":
                raise ValueError(path)
            prefix = "std::os::unix::"
        # verify() selects targets by the leading module. Keep the original
        # path separately, including Linux-only and portable fd module names.
        key = prefix + path
        keys[key] = path
        report[key] = dict(stability="stable", reference=reference(path,role), checked=[])
    verify({"entries":report}, archive)
    result = {"source":sha(raw), "targets": [WIN,LINUX], "members":[
        [keys[k],v["reference"], "".join(str(int(t in v["checked"])) for t in (WIN,LINUX))]
        for k,v in report.items()]}
    print(json.dumps({"source": result["source"], "targets": result["targets"]})[:-1] + ', "members": [')
    print(",\n".join("  "+json.dumps(row) for row in result["members"]))
    print("]}")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
