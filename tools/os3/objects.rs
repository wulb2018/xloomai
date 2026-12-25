//! L15. The driver owns a private tree. Never accept an input path.
use std::{
    env, fs,
    io::{self, Write},
    process,
};
use x_files::objects::{Access, Creation, Evidence, Options, Rights, Root, Target};

fn child(name: &str, creation: Creation) -> Options {
    Options {
        target: Target::Child(vec![name.into()]),
        creation,
        access: Access::Update,
        sparse: false,
    }
}

fn gate() {
    println!("ready");
    io::stdout().flush().unwrap();
    let mut line = String::new();
    io::stdin().read_line(&mut line).unwrap();
    assert!(matches!(line.as_str(), "go\n" | "go\r\n"));
}

fn main() {
    let op = env::args().nth(1).unwrap();
    let path = fs::canonicalize("granted").unwrap();
    let root = Root::directory(
        &path,
        Rights {
            write: true,
            ..Default::default()
        },
    )
    .unwrap();
    let current = || root.open(child("current", Creation::Existing)).unwrap();
    match op.as_str() {
        "create" => {
            gate();
            match root.open(child("race", Creation::Exclusive)) {
                Ok(mut f) => {
                    assert_eq!(f.write(None, b"one").unwrap(), 3);
                    println!("created");
                }
                Err(e) => println!("{:?}", e.kind()),
            }
        }
        "hold" => {
            let mut f = current();
            let id = f.identity().unwrap();
            f.lock(true).unwrap();
            gate();
            f.unlock().unwrap();
            gate();
            assert_eq!(f.identity().unwrap(), id);
            assert_eq!(f.read_at(0, 4).unwrap(), b"old");
            let mut new = current();
            assert_ne!(id, new.identity().unwrap());
            assert_eq!(new.read_at(0, 4).unwrap(), b"new");
            println!("pinned");
        }
        "lock" => {
            let mut f = current();
            match f.lock(true) {
                Ok(()) => println!("locked"),
                Err(e) => println!("{:?}", e.kind()),
            }
        }
        "guard" => {
            let mut opts = child("sentinel", Creation::Existing);
            opts.target = Target::Child(vec!["alias".into(), "sentinel".into()]);
            assert!(root.open(opts).is_err());
            let err = root.remove(&["current".into()], true).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
            #[cfg(unix)]
            {
                let data = fs::canonicalize("no-bin").unwrap();
                assert!(data.is_file());
                assert_eq!(env::var_os("XDG_DATA_HOME").unwrap(), data);
                let trash = Root::directory(
                    &path,
                    Rights {
                        recycle: true,
                        ..Default::default()
                    },
                )
                .unwrap();
                let failure = trash.remove(&["current".into()], true).unwrap_err();
                assert_eq!(failure.kind(), io::ErrorKind::Other);
            }
            assert_eq!(current().read_at(0, 4).unwrap(), b"new");
            println!("refused");
        }
        "interrupt" | "publish" => {
            let mut f = root
                .open(Options {
                    target: Target::Temporary(vec![]),
                    access: Access::Update,
                    creation: Creation::Exclusive,
                    sparse: false,
                })
                .unwrap();
            assert_eq!(f.write(None, b"next").unwrap(), 4);
            f.sync(true).unwrap();
            if op == "interrupt" {
                process::exit(23);
            }
            let mut proof = Evidence::default();
            let result = f.publish(&root, &["current".into()], None, true, &mut proof);
            assert_eq!(proof.visible, Some(true));
            assert!(proof.file_synced);
            assert_eq!(result.is_ok(), proof.directory_synced);
            if let Err(e) = result {
                assert!(cfg!(windows) && e.raw_os_error() == Some(5), "{e}");
            }
            assert!(f.write(None, b"!").is_err());
            println!("visible directory_sync={}", proof.directory_synced);
        }
        _ => panic!("unexpected operation"),
    }
}
