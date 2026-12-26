use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use x_keys::{vault::*, Secret};
struct Temporary {
    inner: MemoryStore,
    locked: AtomicBool,
}
impl Storage for Temporary {
    fn read(&self, r: &Reference) -> Result<Secret> {
        if self.locked.load(Ordering::SeqCst) {
            return Err(Failure::Locked);
        }
        self.inner.read(r)
    }
    fn create(&self, r: &Reference, v: &Secret) -> Result<()> {
        self.inner.create(r, v)
    }
    fn discard(&self, r: &Reference) -> Result<()> {
        self.inner.discard(r)
    }
}
#[cfg(target_os = "linux")]
fn identities(mode: &str, initial: Reference, mut stores: BTreeMap<Backend, Arc<dyn Storage>>) {
    use std::os::unix::fs::OpenOptionsExt;
    assert_eq!(
        std::env::current_dir().unwrap(),
        std::path::Path::new("/work")
    );
    let owner = 65534u32.to_le_bytes().to_vec();
    if mode == "foreign" {
        assert_ne!(initial.binding.subject, owner);
        let err = fs::File::open("first/journal").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        let mut foreign = initial;
        foreign.binding.subject = owner;
        let copy = OpenOptions::new()
            .read(true)
            .write(true)
            .open("second/copy")
            .unwrap();
        assert!(matches!(
            Vault::open(copy, foreign, stores, None),
            Err(Failure::Denied)
        ));
        println!("foreign owner path and copied reference denied");
        return;
    }
    assert_eq!(initial.binding.subject, owner);
    assert_eq!(std::env::var("HOME").unwrap(), "/work/first");
    let target = Backend::RestrictedFile;
    stores.insert(target, Arc::new(SystemStore::new("probe", target).unwrap()));
    let create = mode == "stage";
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .mode(0o600)
        .create_new(create)
        .open("first/journal")
        .unwrap();
    let vault = if create {
        Vault::initialize(file, initial.clone(), stores, None)
    } else {
        Vault::open(file, initial.clone(), stores, None)
    }
    .unwrap();
    let change = Change {
        prior: initial.clone(),
        operation: "move".into(),
        destination: target,
        rotate: false,
    };
    let state = vault.inspect(&change).unwrap();
    if create {
        let next = vault
            .advance(&change, state.revision, Action::Stage)
            .unwrap();
        assert!(next.stage == Stage::Copied);
        std::process::exit(73);
    }
    assert_eq!(mode, "resume");
    assert!(state.stage == Stage::Copied);
    let verified = vault
        .advance(&change, state.revision, Action::Verify)
        .unwrap();
    let active = vault
        .advance(&change, verified.revision, Action::Switch)
        .unwrap();
    assert_eq!(active.current.generation, 2);
    assert_eq!(vault.check(&initial), Err(Failure::Changed));
    vault.check(&active.current).unwrap();
    let restored = vault
        .advance(&change, active.revision, Action::Restore)
        .unwrap();
    assert_eq!(restored.current.generation, 3);
    vault.check(&restored.current).unwrap();
    println!("restricted store resumed after stage, switched=2 restored=3");
}

fn main() {
    let me = principal().unwrap();
    let initial = Reference {
        slot: "fixture".into(),
        generation: 1,
        backend: Backend::Memory,
        binding: Binding {
            authority: me.authority,
            subject: me.subject,
            instance: vec![1],
            caller: vec![2],
            target: "localhost:443".into(),
            purpose: "demo".into(),
            grant: 1,
        },
    };
    let source = Arc::new(MemoryStore::default());
    let dest = Arc::new(Temporary {
        inner: MemoryStore::default(),
        locked: AtomicBool::new(false),
    });
    let marker = "synthetic-value-not-for-journal";
    source
        .create(&initial, &Secret::new(marker.into()))
        .unwrap();
    let mut stores: BTreeMap<Backend, Arc<dyn Storage>> = BTreeMap::new();
    stores.insert(Backend::Memory, source);
    #[cfg(target_os = "linux")]
    if let Some(mode) = std::env::args().nth(1) {
        return identities(&mode, initial, stores);
    }
    stores.insert(Backend::External, dest.clone());
    let file = |create: bool| {
        let mut opts = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        opts.read(true)
            .write(true)
            .create_new(create)
            .open("private")
            .unwrap()
    };
    let open = || Vault::open(file(false), initial.clone(), stores.clone(), None);
    let vault = Vault::initialize(file(true), initial.clone(), stores.clone(), None).unwrap();
    vault.check(&initial).unwrap();
    assert!(matches!(open(), Err(Failure::Changed)));
    for i in 0..4 {
        let mut bad = initial.clone();
        match i {
            0 => bad.binding.subject.push(1),
            1 => bad.binding.target = "localhost:444".into(),
            2 => bad.binding.caller.push(1),
            _ => bad.binding.grant += 1,
        }
        assert_eq!(vault.check(&bad), Err(Failure::Denied));
    }
    drop(vault);
    let change = Change {
        prior: initial.clone(),
        operation: "move".into(),
        destination: Backend::External,
        rotate: false,
    };
    for (action, stage) in [
        (Action::Stage, Stage::Copied),
        (Action::Verify, Stage::Verified),
        (Action::Switch, Stage::Switched),
        (Action::Restore, Stage::Restored),
    ] {
        let v = open().unwrap();
        let j = v.inspect(&change).unwrap();
        let next = v.advance(&change, j.revision, action).unwrap();
        assert!(next.stage == stage);
        drop(v);
        let v = open().unwrap();
        let saved = v.inspect(&change).unwrap();
        assert!(saved.stage == stage && saved.revision == next.revision);
        if stage == Stage::Switched {
            assert_eq!(v.check(&initial), Err(Failure::Changed));
            dest.locked.store(true, Ordering::SeqCst);
            assert_eq!(v.check(&saved.current), Err(Failure::Locked));
            dest.locked.store(false, Ordering::SeqCst);
        }
        if stage == Stage::Restored {
            assert_eq!(saved.current.generation, 3);
        }
        v.check(&saved.current).unwrap();
        drop(v); // Release the exclusive journal lock before the independent audit.
        let data = fs::read("private").unwrap();
        assert!(!data.windows(marker.len()).any(|w| w == marker.as_bytes()));
    }
    file(false).set_len(0).unwrap();
    assert!(matches!(open(), Err(Failure::Uncertain)));
    println!("bindings=4 reopens=4 locked=denied restored=3 truncated=uncertain");
}
