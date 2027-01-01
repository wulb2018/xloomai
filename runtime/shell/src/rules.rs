//! 应用的代码只能用 X 写：挡住别的语言。还有会造成损失的命令，提醒用户。
//! 挡不住所有的绕法，每条命令另外还要用户同意；它让模型一开始就走对路。
use crate::parse::{self, cmd, Method, Parsed, Word};
use std::sync::{Arc, Mutex};

/// 别的语言的解释器、编译器、构建工具和包管理器。末尾的版本号先去掉，`python3.12` 就是 `python`。
const LANGUAGES: &str = "\
    python pythonw py pyw ipython pypy pip pipx uv uvx poetry conda mamba node nodejs npm npx \
    pnpm yarn bun bunx deno corepack nvm tsc tsx ts-node esbuild vite webpack go gofmt cargo \
    rustc rustup gcc g++ cc c++ cpp clang clang++ clang-cl cl tcc nasm make gmake mingw32-make \
    nmake cmake ninja meson msbuild devenv java javac javaw jshell jar gradle gradlew mvn mvnw \
    kotlin kotlinc scala scalac sbt groovy dotnet csc csi vbc fsc fsi nuget mono mcs ruby irb \
    gem bundle rake perl cpan php composer lua luac luajit rscript julia swift swiftc ghc ghci \
    runghc cabal stack erl elixir mix ocaml nim zig tclsh wish osascript autohotkey wscript \
    cscript mshta bash sh zsh dash ksh csh fish wsl busybox";
/// 别的语言的源文件。
const SOURCES: &str = "\
    py pyw pyx ipynb js mjs cjs jsx ts mts cts tsx vue ps1 psm1 bat cmd vbs vbe wsf jse hta sh \
    bash zsh fish go rs c h cc cpp cxx hpp java kt kts groovy scala cs csx fs fsx vb rb pl pm \
    php lua swift jl ex exs hs ahk";
/// 后面跟着另一条命令。
const WRAPPERS: &str = "\
    sudo doas env nohup xargs time exec command builtin nice ionice timeout setsid stdbuf watch \
    call";
/// 参数里写着要运行的命令。
const LAUNCHERS: &str = "\
    schtasks forfiles runas new-scheduledtaskaction set-alias new-alias sal nal wmic conhost";
const DOWNLOADS: &str = "\
    invoke-webrequest iwr invoke-restmethod irm curl wget start-bitstransfer";
const WRITERS: &str = "\
    set-content sc add-content ac out-file tee-object tee new-item ni touch";
const COPIERS: &str = "\
    copy-item copy cp cpi move-item move mv mi rename-item rename ren rni xcopy ln install";

fn is_in(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|n| n == name)
}

/// 会不会被拒绝：返回原因。只看文字，不运行。写法不对、运行不了的命令也在这里说明。
pub fn refuse(command: &str) -> Option<String> {
    let found = match look(command) {
        Ok(found) => found,
        Err(why) => return Some(why),
    };
    if let Some(why) = &found.parsed.error {
        let hint = match command.contains("&&") || command.contains("||") {
            true if cfg!(windows) => {
                "; this is PowerShell 5.1, so write `a && b` as `a; if ($?) { b }`"
            }
            _ => "",
        };
        let why = why.trim_end_matches(['。', '.']);
        return Some(format!(
            "the command is not valid and was not run; {why}{hint}"
        ));
    }
    let writes = found.parsed.writes.iter().chain(&found.writes);
    let written = writes.filter_map(Word::text).find(|f| is_source(f));
    written
        .map(no_file)
        .or_else(|| found.calls.iter().find_map(|c| refuse_call(c)))
        .or_else(|| found.parsed.methods.iter().find_map(refuse_method))
}

/// 会造成损失的命令，返回一句提醒，用在让用户同意的问题里。
pub fn warns(command: &str) -> Option<&'static str> {
    let found = look(command).ok()?;
    let calls = found.calls.iter().filter_map(|c| warn_call(c));
    let methods = found.parsed.methods.iter().filter_map(warn_method);
    calls.chain(methods).min().map(|w| WARNINGS[w as usize])
}

/// 一条命令，连同它套着的命令。
struct Found {
    parsed: Parsed,
    calls: Vec<Vec<Word>>,
    writes: Vec<Word>,
}

/// 看一次要启动 PowerShell，约 0.3 秒。先问 [`refuse`] 再问 [`warns`] 时不用看两遍。
fn look(command: &str) -> Result<Arc<Found>, String> {
    static LAST: Mutex<Option<(String, Arc<Found>)>> = Mutex::new(None);
    crate::check_length(command)?;
    let last = || LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((text, found)) = &*last() {
        if text == command {
            return Ok(found.clone());
        }
    }
    let mut parsed = parse::parse(command)?;
    let mut found = Found {
        calls: vec![],
        writes: vec![],
        parsed: Parsed::default(),
    };
    for call in std::mem::take(&mut parsed.calls) {
        found.add(call, 0);
    }
    found.parsed = parsed;
    let found = Arc::new(found);
    *last() = Some((command.into(), found.clone()));
    Ok(found)
}

impl Found {
    fn add(&mut self, call: Vec<Word>, depth: usize) {
        if let (Some(Word::Text(name)), true) = (call.first(), depth < 8) {
            let args = &call[1..];
            let inner = match &*program(name) {
                "cmd" => self.line(&after_c(args)),
                // `start` 在 cmd 里的第一个参数可能是窗口的标题。
                "start" => {
                    let all = start_process(args);
                    let titled = matches!(all.first(), Some(Word::Text(t)) if t.contains(' '));
                    let rest = if titled { all[1..].to_vec() } else { vec![] };
                    vec![all, rest]
                }
                "start-process" | "saps" => vec![start_process(args)],
                "invoke-item" | "ii" | "explorer" => each(args),
                "start-job" | "sajb" | "start-threadjob" | "invoke-command" | "icm" => {
                    value_of(args, &["filepath"])
                        .map(|f| vec![f.clone()])
                        .into_iter()
                        .collect()
                }
                "find" => args
                    .split(|w| matches!(w.text(), Some("-exec" | "-execdir" | "-ok" | "-okdir")))
                    .skip(1)
                    .map(<[_]>::to_vec)
                    .collect(),
                name if is_in(WRAPPERS, name) => {
                    let skip = |w: &&Word| match w {
                        Word::Text(t) => {
                            t.is_empty()
                                || t.starts_with('-')
                                || t.contains('=')
                                || t.starts_with(|c: char| c.is_ascii_digit() || c == '{')
                        }
                        w => matches!(w, Word::Flag(_)),
                    };
                    vec![args.iter().skip_while(skip).cloned().collect()]
                }
                name if is_in(LAUNCHERS, name) => {
                    let lines: Vec<_> = args.iter().filter_map(Word::text).collect();
                    lines.iter().flat_map(|l| self.line(l)).collect()
                }
                _ => vec![],
            };
            for call in inner {
                self.add(call, depth + 1);
            }
        }
        if !call.is_empty() {
            self.calls.push(call);
        }
    }

    fn line(&mut self, line: &str) -> Vec<Vec<Word>> {
        let parsed = cmd::parse(line);
        self.writes.extend(parsed.writes);
        parsed.calls
    }
}

/// `cmd` 的 `/c`、`/k` 后面的部分。
fn after_c(args: &[Word]) -> String {
    let mut line = String::new();
    let mut found = false;
    for word in args {
        let (Word::Text(text) | Word::Unknown(text)) = word else {
            continue;
        };
        let mut text = text.as_str();
        if !found {
            let lower = text.to_lowercase();
            let Some(at) = ["/c", "/k", "/r"]
                .iter()
                .filter_map(|o| lower.find(o))
                .min()
            else {
                continue;
            };
            found = true;
            text = &text[at + 2..];
        } else if text.contains(' ') && !line.trim().is_empty() {
            line += &format!(" \"{text}\"");
            continue;
        }
        line += " ";
        line += text;
    }
    line.trim().into()
}

/// `Start-Process` 的参数换成要运行的命令：程序在最前面，参数按空格拆开。
fn start_process(args: &[Word]) -> Vec<Word> {
    let (mut program, mut rest) = (None, vec![]);
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word {
            Word::Flag(name) => {
                let name = name.to_lowercase();
                let is = |full: &str| !name.is_empty() && full.starts_with(&name);
                if is("filepath") {
                    program = words.next().cloned();
                } else if ["workingdirectory", "verb", "windowstyle", "credential"]
                    .into_iter()
                    .any(is)
                    || name.starts_with("redirect")
                {
                    words.next();
                }
            }
            Word::Text(t)
                if t.is_empty() || t.starts_with('/') && rest.is_empty() && program.is_none() => {}
            Word::Unknown(t) if t == "$true" || t == "$false" => {}
            Word::Text(t) if program.is_some() || !rest.is_empty() => {
                rest.extend(t.split_whitespace().map(|t| Word::Text(t.into())));
            }
            word => rest.push(word.clone()),
        }
    }
    program.into_iter().chain(rest).collect()
}

fn each(args: &[Word]) -> Vec<Vec<Word>> {
    let words = args.iter().filter(|w| w.text().is_some());
    words.map(|w| vec![w.clone()]).collect()
}

/// 写在这些参数名后面的值。
fn value_of<'a>(args: &'a [Word], names: &[&str]) -> Option<&'a Word> {
    let at = args.iter().position(|w| {
        let name = match w {
            Word::Flag(name) => name.to_lowercase(),
            _ => return false,
        };
        name.len() > 1 && names.iter().any(|full| full.starts_with(&name))
    })?;
    args.get(at + 1)
}

/// 第一个没有参数名的值，是要写的文件，后面的是内容。
fn position(args: &[Word]) -> Option<&Word> {
    let switches = [
        "force",
        "append",
        "nonewline",
        "noclobber",
        "passthru",
        "whatif",
        "a",
    ];
    let named = |at: usize| match at.checked_sub(1).map(|at| &args[at]) {
        Some(Word::Flag(name)) => !switches.contains(&&*name.to_lowercase()),
        _ => false,
    };
    (0..args.len())
        .find(|&at| args[at].text().is_some_and(|t| !t.starts_with('-')) && !named(at))
        .map(|at| &args[at])
}

/// 程序的名字：去掉路径、扩展名和版本号。
fn program(name: &str) -> String {
    let name = name
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let name = [".exe", ".com", ".cmd", ".bat"]
        .iter()
        .find_map(|e| name.strip_suffix(e))
        .unwrap_or(&name);
    let short = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    if short.is_empty() { name } else { short }.into()
}

fn extension(file: &str) -> Option<String> {
    let file = file
        .trim()
        .trim_matches(['"', '\''])
        .trim_end_matches(['.', ' ']);
    let (stem, extension) = file.rsplit(['/', '\\']).next()?.rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_lowercase())
}
fn is_source(file: &str) -> bool {
    extension(file).is_some_and(|e| is_in(SOURCES, &e))
}

fn no_file(file: &str) -> String {
    format!("cannot write {file}: application code can only be written in X")
}
fn no_code(what: &str) -> String {
    format!("cannot use {what}: it runs code that is put together at run time, so it is not clear what it does; write the command directly")
}

fn refuse_call(call: &[Word]) -> Option<String> {
    let (name, args) = match call.split_first()? {
        (Word::Text(name), args) => (name, args),
        (Word::Unknown(text), _) => {
            return Some(format!(
                "it is not clear which program {text} runs; write the program name or its full path"
            ))
        }
        _ => return None,
    };
    let only_x = |what: &str| {
        Some(format!(
            "cannot run {what}: application code can only be written in X; to compute or process data, write a tool in X or use the built-in commands of {}",
            if cfg!(windows) { "PowerShell" } else { "sh" }
        ))
    };
    let texts = || args.iter().filter_map(Word::text);
    let program = program(name);
    let program = program.as_str();
    if is_in(LANGUAGES, program) || is_source(name) {
        return only_x(name);
    }
    match program {
        "powershell" | "pwsh" => {
            return Some(format!(
                "remove {name}: the command already runs in PowerShell"
            ))
        }
        "invoke-expression" | "iex" | "eval" | "add-type" => return Some(no_code(name)),
        // `sh` 里读进来运行另一个文件。
        "." | "source" if !args.is_empty() => return only_x(texts().next().unwrap_or(name)),
        "invoke-wmimethod" | "iwmi" | "invoke-cimmethod" | "icim" | "wmic" => {
            let starts = |t: &str| ["win32_process", "process"].contains(&&*t.to_lowercase());
            if texts().any(starts) && texts().any(|t| t.eq_ignore_ascii_case("create")) {
                return Some(format!(
                    "cannot start a program with {name}, because it could not be stopped; write the command directly"
                ));
            }
        }
        "new-object" => {
            let makes_code = |t: &&str| {
                let t = t.to_lowercase();
                t.contains("scriptcontrol") || t.contains("codeprovider")
            };
            if let Some(what) = texts().find(makes_code) {
                return Some(no_code(what));
            }
            return texts().find(|t| is_source(t)).map(no_file);
        }
        "cmd" if after_c(args).is_empty() => {
            return Some(
                "write `cmd /c command`; cmd cannot read commands from somewhere else".into(),
            )
        }
        _ => {}
    }
    let written = if is_in(WRITERS, program) {
        let mut files = vec![position(args)];
        files.extend(["path", "literalpath", "filepath", "name"].map(|n| value_of(args, &[n])));
        files
            .into_iter()
            .flatten()
            .filter_map(Word::text)
            .find(|f| is_source(f))
    } else if is_in(DOWNLOADS, program) {
        let remote = args.iter().any(|w| match w {
            Word::Flag(f) => f == "O" || f == "-remote-name",
            Word::Text(t) => t == "-O" || t == "--remote-name",
            _ => false,
        });
        texts().find(|t| (remote || !t.contains("://")) && is_source(t))
    } else if is_in(COPIERS, program) {
        let to = value_of(args, &["destination", "newname"]).and_then(Word::text);
        let to = to.or_else(|| texts().last());
        let same = |to: &str| texts().any(|t| t != to && extension(t) == extension(to));
        to.filter(|to| is_source(to) && !same(to))
    } else {
        None
    };
    written.map(no_file)
}

fn refuse_method(m: &Method) -> Option<String> {
    let texts = || m.args.iter().filter_map(Word::text);
    let code = m.on.contains("scriptblock]") && m.name == "create"
        || m.on.contains("codeprovider")
        || m.on.contains("codedom")
        || m.on.contains("assembly]") && m.name.starts_with("load")
        || [
            "frombase64string",
            "invokescript",
            "newscriptblock",
            "addscript",
        ]
        .contains(&&*m.name);
    if code {
        return Some(no_code(&m.name));
    }
    if ["start", "run", "exec", "shellexecute"].contains(&&*m.name) {
        let mut found = Found {
            parsed: Parsed::default(),
            calls: vec![],
            writes: vec![],
        };
        let first = texts().next()?;
        found.add(vec![Word::Text(first.into())], 0);
        for call in cmd::parse(&texts().collect::<Vec<_>>().join(" ")).calls {
            found.add(call, 0);
        }
        return found.calls.iter().find_map(|c| refuse_call(c));
    }
    let writes = [
        "write",
        "append",
        "create",
        "openwrite",
        "save",
        "download",
        "new",
    ];
    if m.name == "open" || writes.iter().any(|w| m.name.starts_with(w)) {
        return texts()
            .find(|t| !t.contains("://") && is_source(t))
            .map(no_file);
    }
    let on_file = m.on.ends_with("file]") && ["copy", "move", "replace"].contains(&&*m.name);
    if on_file || ["copyto", "moveto"].contains(&&*m.name) {
        let first = texts().next().and_then(extension);
        let last = texts().last()?;
        return (is_source(last) && (m.args.len() == 1 || first != extension(last)))
            .then(|| no_file(last));
    }
    None
}

/// 越靠前越严重。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Warning {
    Disk,
    Power,
    Delete,
    Registry,
    Kill,
    Discard,
    Install,
    System,
    Admin,
}
use Warning::*;
const WARNINGS: [&str; 9] = [
    "erases a disk or a partition",
    "shuts down or restarts the computer, or signs out",
    "deletes files",
    "changes the registry",
    "stops other programs or services",
    "discards changes that are not committed",
    "installs or uninstalls programs",
    "changes system settings",
    "runs as administrator",
];
const DANGERS: &[(Warning, &str)] = &[
    (
        Disk,
        "\
        format format-volume clear-disk initialize-disk remove-partition new-partition diskpart \
        fdisk parted wipefs",
    ),
    (
        Power,
        "shutdown stop-computer restart-computer logoff reboot poweroff halt",
    ),
    (
        Delete,
        "\
        remove-item ri rm rmdir rd del erase unlink shred truncate clear-recyclebin \
        clear-content clc",
    ),
    (Registry, "regedit setx"),
    (
        Kill,
        "\
        stop-process spps kill taskkill stop-service spsv restart-service suspend-service pkill \
        killall",
    ),
    (
        Install,
        "\
        winget choco scoop msiexec install-module install-package uninstall-package \
        add-appxpackage remove-appxpackage apt apt-get dnf yum pacman apk zypper brew snap dpkg \
        rpm",
    ),
    (
        System,
        "\
        netsh bcdedit icacls takeown set-acl set-executionpolicy schtasks \
        register-scheduledtask unregister-scheduledtask set-service new-service \
        set-mppreference add-mppreference new-netfirewallrule set-netfirewallrule \
        remove-netfirewallrule set-netfirewallprofile set-date powercfg dism chmod chown \
        crontab systemctl mount umount",
    ),
    (Admin, "runas sudo doas"),
];

fn warn_call(call: &[Word]) -> Option<Warning> {
    let (name, args) = call.split_first()?;
    let name = program(name.text()?);
    let words: Vec<_> = args
        .iter()
        .map(|w| match w {
            Word::Text(t) | Word::Unknown(t) => t.to_lowercase(),
            Word::Flag(t) => format!("-{}", t.to_lowercase()),
            Word::Block => String::new(),
        })
        .collect();
    let has = |any: &[&str]| words.iter().any(|w| any.contains(&&**w));
    let registry = |w: &String| {
        ["hklm:", "hkcu:", "hkcr:", "hku:", "registry::"]
            .iter()
            .any(|p| w.starts_with(p))
    };
    let changes = [
        "set-", "new-", "remove-", "clear-", "copy-", "move-", "rename-",
    ];
    let short = [
        "sp", "rp", "ni", "ri", "rm", "del", "rd", "rmdir", "erase", "cp", "copy", "mv", "move",
    ];
    if words.iter().any(registry)
        && (changes.iter().any(|c| name.starts_with(c)) || short.contains(&&*name))
    {
        return Some(Registry);
    }
    let special = match &*name {
        "reg" => has(&[
            "add", "delete", "import", "restore", "copy", "load", "unload",
        ])
        .then_some(Registry),
        "robocopy" => has(&["/mir", "/purge", "/mov", "/move"]).then_some(Delete),
        "find" => has(&["-delete"]).then_some(Delete),
        name if name.starts_with("mkfs") => Some(Disk),
        "dd" => words
            .iter()
            .any(|w| w.starts_with("of=/dev/"))
            .then_some(Disk),
        "net" => has(&["stop"])
            .then_some(Kill)
            .or(has(&["user", "localgroup"]).then_some(System)),
        // PowerShell 里不带扩展名的 `sc` 是 `Set-Content`。
        "sc" => has(&["stop", "delete"])
            .then_some(Kill)
            .or(has(&["create", "config"]).then_some(System)),
        "git" => {
            let forced = has(&["-f", "--force", "--hard"]);
            (has(&["clean", "restore"])
                || has(&["reset", "push", "checkout", "switch", "branch"]) && forced
                || has(&["checkout"]) && has(&["--", "."])
                || has(&["stash"]) && has(&["drop", "clear"]))
            .then_some(Discard)
        }
        "start-process" | "saps" | "start" => has(&["runas"]).then_some(Admin),
        "systemctl" if has(&["poweroff", "reboot", "halt"]) => Some(Power),
        "systemctl" if has(&["status", "show", "list-units"]) => return None,
        _ => None,
    };
    let listed = || DANGERS.iter().find(|(_, names)| is_in(names, &name));
    special.or_else(|| listed().map(|(w, _)| *w))
}

fn warn_method(m: &Method) -> Option<Warning> {
    match &*m.name {
        "delete" => Some(Delete),
        "kill" => Some(Kill),
        "setvalue" | "deletesubkey" | "deletesubkeytree" | "createsubkey" => Some(Registry),
        "setenvironmentvariable" if m.args.len() > 2 => Some(System),
        _ => None,
    }
}
