//! 大模型能用的工具：名字、说明和参数。

use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Map, Value};

use crate::model::Tool;

pub(super) const MANUALS: [(&str, &str); 7] = [
    ("apps", include_str!("../../../skills/x-lang/references/apps.md")),
    ("network", include_str!("../../../skills/x-lang/references/network.md")),
    ("files", include_str!("../../../skills/x-lang/references/files.md")),
    ("stdlib", include_str!("../../../skills/x-lang/references/stdlib.md")),
    ("strands", include_str!("../../../skills/x-lang/references/strands.md")),
    ("testing", include_str!("../../../skills/x-lang/references/testing.md")),
    ("diagnostics", include_str!("../../../skills/x-lang/references/diagnostics.md")),
];

/// 只看不改的工具，帮手都能用。
pub(super) const READS: [&str; 11] = [
    "list_files", "read_file", "search_files", "find_code", "read_manual", "use_skill", "search_web", "read_web",
    "list_folder", "read_computer_file", "search_folder",
];

/// 用户要先看计划时，点头以前不能用的。
pub(super) const ACTS: [&str; 13] = [
    "write_file", "edit_file", "delete_file", "restore_version", "deliver", "change_file",
    "run_program", "helpers", "schedule", "save_skill", "command", "use_connector", "command_output",
];

pub(super) fn parse<T: DeserializeOwned>(input: &Value) -> Result<T, String> {
    // SDK 解不开参数时放在这个字段里，原文要还给大模型看。
    if input.is_string() || input.get("INVALID_JSON").is_some() {
        return Err(format!("参数不是完整的 JSON，再写一次：{input}"));
    }
    serde_json::from_value(input.clone()).map_err(|e| format!("参数不对：{e}"))
}

macro_rules! inputs {
    ($($(#[$m:meta])* $name:ident { $($(#[$f:meta])* $field:ident: $t:ty),* $(,)? })*) => {
        $(
            $(#[$m])*
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            pub(super) struct $name { $($(#[$f])* pub(super) $field: $t),* }
        )*
    };
}

inputs! {
    Nothing {}
    OpenApp { name: String, #[serde(default)] create: bool }
    PathOnly { path: String }
    Search { text: String }
    WriteFile { path: String, content: String }
    EditFile { path: String, old: String, new: String }
    ReadManual { name: String }
    KeyWanted { name: String, host: String, why: String }
    Background { strand: String, tool: String }
    PracticeFile { need: String, path: String, text: String }
    ProgramWanted { need: String, program: String, why: String }
    Run {
        #[serde(default)] keys: Vec<KeyWanted>,
        #[serde(default)] background: Vec<Background>,
        #[serde(default)] programs: Vec<ProgramWanted>,
        #[serde(default)] files: Vec<PracticeFile>,
    }
    CallTool { strand: String, tool: String, #[serde(default = "no_args")] args: Value }
    LookAt { #[serde(default)] dark: bool }
    TryUi { code: String }
    Deliver { said: String }
    Restore { version: u32 }
    AskUser { question: String, choices: Vec<String> }
    PlanStep { text: String, #[serde(default)] done: bool }
    Plan { steps: Vec<PlanStep> }
    Remember { #[serde(default)] add: Option<String>, #[serde(default)] remove: Option<String> }
    UseSkill { name: String, #[serde(default)] file: Option<String> }
    SaveSkill { name: String, about: String, text: String }
    Schedule {
        action: String,
        #[serde(default)] task: Option<String>,
        #[serde(default)] after_minutes: Option<i64>,
        #[serde(default)] every_minutes: Option<i64>,
        #[serde(default)] daily_at: Option<String>,
        #[serde(default)] id: Option<u32>,
    }
    HelperTask { title: String, task: String, #[serde(default)] writes: bool }
    Helpers { tasks: Vec<HelperTask> }
    ProposePlan { text: String }
    Words { words: String }
    Url { url: String }
    SearchFolder { path: String, text: String }
    ReadComputerFile {
        path: String,
        #[serde(default)] pages: Option<String>,
        #[serde(default)] picture: bool,
    }
    FindCode {
        action: String,
        path: String,
        #[serde(default)] line: Option<u32>,
        #[serde(default)] name: Option<String>,
    }
    ChangeFile {
        action: String,
        path: String,
        #[serde(default)] content: Option<String>,
        #[serde(default)] to: Option<String>,
    }
    RunProgram {
        program: String,
        #[serde(default)] args: Vec<String>,
        #[serde(default)] folder: Option<String>,
        why: String,
    }
}

inputs! {
    RunCommand {
        command: String,
        why: String,
        #[serde(default)] folder: Option<String>,
        #[serde(default)] wait_seconds: Option<u64>,
    }
    CommandOutput { id: u32, #[serde(default)] wait_seconds: Option<u64>, #[serde(default)] stop: bool }
    Connectors {
        action: String,
        #[serde(default)] name: Option<String>,
        #[serde(default)] why: Option<String>,
        #[serde(default)] command: Option<String>,
        #[serde(default)] args: Vec<String>,
        #[serde(default)] env: Map<String, Value>,
        #[serde(default)] url: Option<String>,
        #[serde(default)] headers: Map<String, Value>,
    }
    UseConnector { name: String, tool: String, why: String, #[serde(default = "no_args")] args: Value }
}

fn no_args() -> Value {
    json!({})
}

pub(super) fn tools() -> Vec<Tool> {
    let object = |properties: Value, required: &[&str]| {
        json!({
            "type": "object", "properties": properties,
            "required": required, "additionalProperties": false,
        })
    };
    let nothing = || object(json!({}), &[]);
    let text = |about: &str| json!({"type": "string", "description": about});
    let path = || text("相对于应用目录的路径，例如 ledger.x、ui/index.html、x.pack");
    let full = || text("全路径，例如 D:\\照片\\2026");
    let manuals: Vec<_> = MANUALS.iter().map(|m| m.0).collect();
    let tool = |name, about, input| Tool { name, about, input };
    vec![
        tool(
            "plan",
            "写下或者更新计划，用户会看到每一步做到哪了。要做三步以上的事先写计划，做完一步就更新。",
            object(
                json!({"steps": {
                    "type": "array", "minItems": 1, "maxItems": 12,
                    "items": object(
                        json!({
                            "text": text("这一步做什么，用平常的话，不超过十五个字"),
                            "done": {"type": "boolean", "description": "做完了写 true"},
                        }),
                        &["text"],
                    ),
                }}),
                &["steps"],
            ),
        ),
        tool(
            "propose_plan",
            "把打算怎样做给用户看，等他点头再动手。用户说要先看计划时必须用；要推翻已有的东西重做时也用。",
            object(
                json!({"text": text("要做成什么样、分几步、有什么取舍，用平常的话，不超过二十行")}),
                &["text"],
            ),
        ),
        tool(
            "helpers",
            "派几个帮手同时做事，各有各的对话，做完把结论交回来。适合查几样资料、看一大堆文件、\
             分头写互不相干的文件。它们看不到这里的对话，所以每件事要写全：背景、要什么、写到哪个文件。\
             一两步就能做完的事自己做。",
            object(
                json!({"tasks": {
                    "type": "array", "minItems": 1, "maxItems": 6,
                    "items": object(
                        json!({
                            "title": text("这件事叫什么，不超过十个字，给用户看"),
                            "task": text("要做的事，写全"),
                            "writes": {"type": "boolean", "description": "要改应用的源文件时写 true，几个帮手不能改同一个文件"},
                        }),
                        &["title", "task"],
                    ),
                }}),
                &["tasks"],
            ),
        ),
        tool(
            "open_app",
            "打开一个应用，之后的工具都对它起作用。返回它有哪些文件。",
            object(
                json!({
                    "name": text("应用的名字，也是包名：小写字母、数字、下划线，例如 todo"),
                    "create": {"type": "boolean", "description": "新建时写 true"},
                }),
                &["name"],
            ),
        ),
        tool("list_files", "列出应用的源文件。", nothing()),
        tool("read_file", "读一个源文件的全文。", object(json!({"path": path()}), &["path"])),
        tool(
            "search_files",
            "在应用的所有源文件里找一段文字，返回文件、行号和那一行。",
            object(json!({"text": text("要找的文字，一字不差")}), &["text"]),
        ),
        tool(
            "find_code",
            "按 X 代码的意思找：definition 名字在哪里定义，references 哪些地方用到它，\
             implementations 哪些线提供这个接口（名字是接口的成员时，是实现它的函数），about 它的类型和说明，\
             outline 一个文件里有哪些声明。改名字、改参数以前先看 references，改接口以前再看 implementations，\
             比 search_files 准。",
            object(
                json!({
                    "action": {"type": "string", "enum": ["definition", "references", "implementations", "about", "outline"]},
                    "path": text("用到这个名字的 .x 文件，例如 ledger.x"),
                    "line": {"type": "integer", "description": "名字在第几行，差几行也找得到。outline 不用写"},
                    "name": text("名字，例如 add 或者 store.add。outline 不用写"),
                }),
                &["action", "path"],
            ),
        ),
        tool(
            "write_file",
            "写一个源文件的全文，没有就新建，有就换掉。代码只能是 .x，界面放在 ui/ 里，只能是 \
             .html、.css、.js、.svg、.json，别的语言写不进去。这一轮的文件都写完以后自动检查，诊断附在结果里。",
            object(json!({"path": path(), "content": text("文件的全文")}), &["path", "content"]),
        ),
        tool(
            "edit_file",
            "改源文件里的一处：把 old 换成 new。old 要和文件里的一字不差，而且只出现一次。改完自动检查。",
            object(
                json!({"path": path(), "old": text("原来的文字"), "new": text("新的文字")}),
                &["path", "old", "new"],
            ),
        ),
        tool("delete_file", "删掉一个源文件。", object(json!({"path": path()}), &["path"])),
        tool(
            "read_manual",
            "读 X 手册的一本：apps 从头搭应用，network 联网、JSON、大模型和网页服务，stdlib 标准库，\
             strands 线、并发和状态，testing 测试，diagnostics 诊断怎么改。",
            object(json!({"name": {"type": "string", "enum": manuals}}), &["name"]),
        ),
        tool("test", "运行应用的所有测试。", nothing()),
        tool(
            "run",
            "编译并试运行：另外启动一份，数据是复制出来的，用户看不到，随便试。界面也打开在看不见的窗口里，\
             之后用 look 看、用 try_ui 操作。应用要联网、用 key 时由程序问用户，不用你先问。\
             返回可以调用的工具、界面上的文字和脚本错误。",
            object(
                json!({
                    "keys": {
                        "type": "array",
                        "description": "x.pack 里每个 allow key 写一项",
                        "items": object(
                            json!({
                                "name": text("x.pack 里写的名字"),
                                "host": text("这个 key 发给哪里，例如 api.openai.com"),
                                "why": text("用来做什么，接在“用来”后面给用户看，例如 查天气"),
                            }),
                            &["name", "host", "why"],
                        ),
                    },
                    "background": {
                        "type": "array",
                        "description": "要一直运行的工具，例如定时检查的循环",
                        "items": object(
                            json!({
                                "strand": text("线的全名，例如 reminder.Reminders"),
                                "tool": text("工具名，例如 serve"),
                            }),
                            &["strand", "tool"],
                        ),
                    },
                    "programs": {
                        "type": "array",
                        "description": "线里每个 process.Program 的依赖写一项",
                        "items": object(
                            json!({
                                "need": text("哪个依赖，例如 git"),
                                "program": text("用户装好的哪个程序，写名字或者 .exe 的全路径，例如 git"),
                                "why": text("用来做什么，接在“用来”后面给用户看，例如 看照片的修改记录"),
                            }),
                            &["need", "program", "why"],
                        ),
                    },
                    "files": {
                        "type": "array",
                        "description": "软件要用户选文件夹时，练习用的文件夹里先放好哪些文件",
                        "items": object(
                            json!({
                                "need": text("哪个依赖，例如 photos"),
                                "path": text("相对于那个文件夹，例如 2026/海边.txt"),
                                "text": text("内容"),
                            }),
                            &["need", "path", "text"],
                        ),
                    },
                }),
                &[],
            ),
        ),
        tool(
            "look",
            "看试运行的界面现在是什么样，得到一张截图。",
            object(json!({"dark": {"type": "boolean", "description": "true 时看系统是深色时的样子"}}), &[]),
        ),
        tool(
            "try_ui",
            "在试运行的界面里操作，像用户一样点和输入，返回做完以后界面上的文字和脚本错误。\
             能用 `await ui.type(哪个框, 文字)`、`await ui.click(哪个按钮)`、`await ui.key(\"Enter\")`、\
             `await ui.wait(毫秒)`、`ui.text()`；“哪个”写看得见的文字、提示文字或者 CSS 选择器。\
             也可以写别的 JavaScript，用 return 返回要看的值。",
            object(json!({"code": text("要运行的 JavaScript")}), &["code"]),
        ),
        tool(
            "call_tool",
            "直接调用一个 X 工具。正在试运行时试的是新版本；没有试运行、而软件正开着时，用的是用户的真数据，\
             可以替用户操作。试运行时一次最多 120 秒，到时间取消并撤销，多半是循环停不下来。",
            object(
                json!({
                    "strand": text("线的全名，例如 todo.Todo"),
                    "tool": text("工具名"),
                    "args": {"type": "object", "description": "参数，按工具说明写"},
                }),
                &["strand", "tool"],
            ),
        ),
        tool("app_log", "看应用是不是还在运行，以及最近的日志。", nothing()),
        tool(
            "deliver",
            "交付：做成一个 exe 并打开它；软件正开着时直接换上新版本，数据留着。\
             要先通过测试、试运行没有错误、看过也操作过界面。交付以后这一轮就结束了，要告诉用户的话写在 said 里。",
            object(
                json!({"said": text("给用户看的两三句话：做好了什么，怎么用，有什么要知道的")}),
                &["said"],
            ),
        ),
        tool("versions", "列出交付过的版本。", nothing()),
        tool(
            "restore_version",
            "把源码换成以前的一版。换完还要测试、试运行、交付。",
            object(json!({"version": {"type": "integer", "description": "第几版"}}), &["version"]),
        ),
        tool(
            "ask_user",
            "问用户一个问题，等他选一个或者自己打字回答。只在选错了要大改时用。",
            object(
                json!({
                    "question": text("问题，用平常的话，不超过两句"),
                    "choices": {
                        "type": "array", "items": {"type": "string"}, "minItems": 2, "maxItems": 4,
                        "description": "可以选的答案，每个不超过十个字，推荐的放第一个",
                    },
                }),
                &["question", "choices"],
            ),
        ),
        tool(
            "remember",
            "长期记住一件关于用户的事，例如他喜欢的界面、常用的称呼，以后做别的软件也用得上。不记 key 和密码。",
            object(
                json!({"add": text("要记的一句话"), "remove": text("去掉含有这段文字的旧记录")}),
                &[],
            ),
        ),
        tool(
            "use_skill",
            "读一个技能：写好的做事方法。“现在的情况”里列着有哪些，要做的事对得上就先读。",
            object(
                json!({
                    "name": text("技能的名字"),
                    "file": text("技能里的另一个文件，例如 references/a.md；读 SKILL.md 时不写"),
                }),
                &["name"],
            ),
        ),
        tool(
            "save_skill",
            "把一套做法存成技能，以后每个软件里都能用。用户说“以后都这样做”，或者同一类事做了几次以后用。",
            object(
                json!({
                    "name": text("名字，例如 周报"),
                    "about": text("什么时候用，一两句，以后只看这句来决定读不读"),
                    "text": text("怎样做，Markdown"),
                }),
                &["name", "about", "text"],
            ),
        ),
        tool(
            "schedule",
            "定时：add 加一个，list 看有哪些，remove 去掉一个。到时候你会收到 task 里的话，照着做。\
             只有软件开着时才会做，每次都要花用户的钱，所以用户要求了才加。三种时间只写一个。",
            object(
                json!({
                    "action": {"type": "string", "enum": ["add", "list", "remove"]},
                    "task": text("到时候要做的事，写全，那时你可能不记得现在的对话"),
                    "after_minutes": {"type": "integer", "description": "过几分钟做一次"},
                    "every_minutes": {"type": "integer", "description": "每隔几分钟做"},
                    "daily_at": text("每天几点，例如 09:00"),
                    "id": {"type": "integer", "description": "remove 时写第几个"},
                }),
                &["action"],
            ),
        ),
        tool(
            "search_web",
            "上网搜索，返回标题、网址和摘要。接口怎么用、今天的事，不要凭记忆，先查。",
            object(json!({"words": text("搜什么")}), &["words"]),
        ),
        tool("read_web", "打开一个公开的网页，返回上面的文字。", object(json!({"url": text("网址")}), &["url"])),
        tool(
            "list_folder",
            "看用户电脑上的一个文件夹里有什么。第一次用到一个文件夹时程序会问用户，不用你先问。",
            object(json!({"path": full()}), &["path"]),
        ),
        tool(
            "read_computer_file",
            "读用户电脑上的一个文字文件或者 PDF，或者看一张图片。",
            object(
                json!({
                    "path": full(),
                    "pages": text("PDF 的哪几页，例如 3 或者 3-8，不写就从头"),
                    "picture": {
                        "type": "boolean",
                        "description": "PDF 要看版面、图表，或者那一页没有文字时写 true，把那几页画成图，一次最多 5 页",
                    },
                }),
                &["path"],
            ),
        ),
        tool(
            "search_folder",
            "在用户电脑的一个文件夹里找文件名或者内容带有某段文字的文件。",
            object(json!({"path": full(), "text": text("要找的文字")}), &["path", "text"]),
        ),
        tool(
            "change_file",
            "改用户电脑上的文件：write 写一个文字文件，folder 新建文件夹，move 移动或改名，bin 放进回收站。\
             不能写源代码。",
            object(
                json!({
                    "action": {"type": "string", "enum": ["write", "folder", "move", "bin"]},
                    "path": full(),
                    "content": text("write 时的全文"),
                    "to": text("move 时的新路径，全路径"),
                }),
                &["action", "path"],
            ),
        ),
        tool(
            "command",
            "运行一条 PowerShell 命令，例如用 git、查电脑的情况、批量改名、转换文件。每条都会先问用户。\
             一直用同一个程序时改用 run_program，用户只用同意一次。\n\
             是 PowerShell 5.1：没有 `&&`，写成 `a; if ($?) { b }`；没有输入，会等人回答的程序要加上不用问的参数；\
             读写文件默认是 UTF-8；程序名直接写。能直接用 `x` 和 `xhost`。\n\
             拒绝运行别的语言的解释器、编译器、包管理器和脚本，也拒绝写别的语言的源文件。\
             看文件、找文件用 list_folder、read_computer_file、search_folder，不用命令。",
            object(
                json!({
                    "command": text("命令"),
                    "why": text("用来做什么，接在“用来”后面给用户看，用平常的话，例如 看这个项目最近改了什么"),
                    "folder": text("在哪个文件夹里运行，全路径。不写就是应用的目录"),
                    "wait_seconds": {
                        "type": "integer", "minimum": 0, "maximum": 600,
                        "description": "最多等多久，默认 120。到时候还没做完就留在后台，写 0 直接放到后台",
                    },
                }),
                &["command", "why"],
            ),
        ),
        tool(
            "command_output",
            "看后台的命令新写出来的内容，或者停掉它。命令做完时会告诉你，不用隔一会儿就来看。",
            object(
                json!({
                    "id": {"type": "integer", "description": "后台命令的编号"},
                    "wait_seconds": {
                        "type": "integer", "minimum": 0, "maximum": 600,
                        "description": "等它做完，最多等多久，默认不等",
                    },
                    "stop": {"type": "boolean", "description": "true 时停掉它"},
                }),
                &["id"],
            ),
        ),
        tool(
            "connectors",
            "外面的工具（MCP 服务）：别人做好的，用来连 GitHub、Notion、数据库这类东西。list 看接了哪些，\
             tools 看一个有哪些工具、参数怎么写，add 接一个新的，remove 去掉一个。\
             add 以前先上网查它现在的安装说明，只用官方的。要 key 或者 token 的地方写 `${key}`，程序会教用户自己存。",
            object(
                json!({
                    "action": {"type": "string", "enum": ["list", "tools", "add", "remove"]},
                    "name": text("名字，字母、数字、`-`、`_`，例如 github"),
                    "why": text("add 时写接上它做什么，接在“用来”后面给用户看"),
                    "command": text("add 一个程序时写启动的程序，例如 npx"),
                    "args": {"type": "array", "items": {"type": "string"}, "description": "程序的参数"},
                    "env": {"type": "object", "description": "给程序的环境变量，例如 {\"GITHUB_TOKEN\": \"${key}\"}"},
                    "url": text("add 一个网址时写它，例如 https://example.com/mcp"),
                    "headers": {"type": "object", "description": "请求头，例如 {\"Authorization\": \"Bearer ${key}\"}"},
                }),
                &["action"],
            ),
        ),
        tool(
            "use_connector",
            "用外面的工具。先用 connectors 的 tools 看参数怎么写。第一次用一个工具时程序会问用户。",
            object(
                json!({
                    "name": text("哪一个，例如 github"),
                    "tool": text("它的哪个工具"),
                    "args": {"type": "object", "description": "参数，按它的说明写"},
                    "why": text("用来做什么，接在“用来”后面给用户看"),
                }),
                &["name", "tool", "why"],
            ),
        ),
        tool(
            "run_program",
            "启动用户电脑上的一个程序，等它结束，返回它的输出。每个新程序都会先问用户，他可以选以后都不用问。\
             别的语言的解释器、编译器和命令行（python、node、cmd、powershell 等）启动不了。",
            object(
                json!({
                    "program": text("程序名或者全路径，例如 ffmpeg"),
                    "args": {"type": "array", "items": {"type": "string"}, "description": "参数，一项一个"},
                    "folder": text("在哪个文件夹里运行，全路径"),
                    "why": text("为什么要运行，给用户看，接在“用来”后面"),
                }),
                &["program", "why"],
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_are_checked() {
        assert!(parse::<WriteFile>(&json!({"path": "a.x"})).is_err());
        assert!(parse::<WriteFile>(&json!({"path": "a.x", "content": "", "more": 1})).is_err());
        assert!(parse::<Nothing>(&json!({"INVALID_JSON": "{\"a"})).is_err());
        assert!(parse::<Run>(&json!({})).is_ok());
    }

    #[test]
    fn names_differ() {
        let mut names: Vec<_> = tools().iter().map(|t| t.name).collect();
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all);
        for name in READS.iter().chain(&ACTS) {
            assert!(names.contains(name), "{name}");
        }
    }
}
