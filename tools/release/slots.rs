use anyhow::{ensure, Result};
use std::{
    env, fs,
    io::Write,
    path::Path,
    process::{self, Command},
    sync::Arc,
    time::Duration,
};
use x_runtime::release::{launcher::*, *};

struct Host {
    interrupt: bool,
    case: String,
}
fn check(launch: &Launch, version: &str) -> Result<()> {
    ensure!(launch.version == version);
    ensure!(fs::read(&launch.config)? == version.as_bytes());
    let output = Command::new(&launch.path).output()?;
    ensure!(output.status.success() && std::str::from_utf8(&output.stdout)?.trim() == version);
    Ok(())
}
impl Supervisor for Host {
    fn approved(&self, p: &Proposal) -> bool {
        p.operation == "trial"
            && p.product == "private"
            && p.from_version == "old"
            && p.to_version == "new"
            && p.permissions == [1; 32]
    }
    fn trusted(&self, p: &Proposal) -> bool {
        self.approved(p)
    }
    fn rollback_allowed(&self, p: &Proposal) -> bool {
        self.approved(p)
    }
    fn convert(&self, _: &Proposal, old: &[u8]) -> Result<Vec<u8>> {
        ensure!(old == b"old");
        Ok(b"new".to_vec())
    }
    fn switch(&self, _: &Proposal, l: &Launch, restoring: bool) -> Result<()> {
        let v = if restoring { "old" } else { "new" };
        check(l, v)?;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{}.switches", self.case))?;
        file.write_all(v.as_bytes())?;
        file.sync_all()?;
        if self.interrupt && !restoring {
            process::exit(73);
        }
        Ok(())
    }
    fn health(&self, _: &Proposal) -> Result<Health> {
        Ok(Health::Passed)
    }
    fn stop(&self, current: &Launch) -> Result<()> {
        check(current, "old")
    }
}
fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let step = args.next().unwrap();
    let case = args.next().unwrap();
    if step == "imports" {
        println!(
            "{}",
            serde_json::to_string(&inspect(&fs::read(case)?)?.imports)?
        );
        return Ok(());
    }
    ensure!(matches!(case.as_str(), "normal" | "interrupt" | "abrupt"));
    let root = env::current_dir()?.join(&case);
    ensure!(fs::read(root.join("user.data"))? == b"private");
    let mut policy = Policy {
        publisher: fs::read("publisher")?.try_into().unwrap(),
        product: "private".into(),
        target: Platform::host(),
        bundle: Bundle::Application,
        limits: Limits {
            count: 256,
            packed: 8388608,
            expanded: 8388608,
            single: 8388608,
        },
        roles: Default::default(),
        provided: Default::default(),
    };
    for v in ["old", "new"] {
        let data = fs::read(format!("{v}{}", env::consts::EXE_SUFFIX))?;
        policy.roles.insert(digest(&data)?, Kind::Executable);
        for name in inspect(&data)?.imports {
            policy.provided.insert(name, "fixture".into());
        }
    }
    let supervisor = Arc::new(Host {
        interrupt: step == "interrupt",
        case: case.clone(),
    });
    let open = || {
        Launcher::open(
            root.clone(),
            policy.clone(),
            supervisor.clone(),
            Duration::from_secs(120),
        )
    };
    let app = open()?;
    ensure!(open().is_err());
    match step.as_str() {
        "install" => {
            check(&app.install(&fs::read("old.pkg")?, b"old")?, "old")?;
        }
        "offer" => {
            check(&app.current()?, "old")?;
            app.offer("trial", &fs::read("new.pkg")?, [1; 32])?;
        }
        "uninstall" => {
            let old = app.current()?;
            check(&old, "old")?;
            app.uninstall()?;
            ensure!(!Path::new(&old.path).exists() && fs::read(old.config)? == b"old");
            ensure!(app.current().is_err());
        }
        _ => {
            let state = app.read("trial")?;
            let (before, action, after) = match step.as_str() {
                "confirm" => (Phase::Offered, Action::Confirm, Phase::Confirmed),
                "stage" => (Phase::Confirmed, Action::Stage, Phase::Staged),
                "backup" => (Phase::Staged, Action::Backup, Phase::Saved),
                "convert" => (Phase::Saved, Action::Convert, Phase::Migrated),
                "switch" | "interrupt" => (Phase::Migrated, Action::Switch, Phase::Activated),
                "healthy" => (Phase::Activated, Action::MarkHealthy, Phase::Healthy),
                "commit" => (Phase::Healthy, Action::Commit, Phase::Committed),
                "restore" => (
                    if case != "interrupt" {
                        Phase::Committed
                    } else {
                        Phase::Activated
                    },
                    Action::Restore,
                    Phase::Restored,
                ),
                _ => unreachable!(),
            };
            ensure!(state.phase == before);
            if step == "restore" && case == "interrupt" {
                ensure!(app.current().is_err());
                ensure!(app.evidence(&state.proposal, state.revision)?.failed);
            }
            let next = app.advance(&state.proposal, state.revision, action)?;
            ensure!(next.phase == after && next.revision > state.revision);
            ensure!(app
                .advance(&state.proposal, state.revision, action)
                .is_err());
            check(
                &app.current()?,
                if next.active == next.proposal.previous {
                    "old"
                } else {
                    "new"
                },
            )?;
        }
    }
    // Keep the launcher and its lock alive until the parent kills this child.
    if case == "abrupt" {
        fs::write("completed", step)?;
        loop {
            std::thread::park();
        }
    }
    Ok(())
}
