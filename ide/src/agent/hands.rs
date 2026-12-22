//! 不用问用户的那些工具，智能体自己和帮手共用。

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use serde_json::Value;
use x_code::Code;

use super::{shows_only, tools::*};
use crate::{
    apps::App,
    computer::{self, Content, Grants},
    model::Input,
    process,
    screen::Pages,
    skills, web,
};

#[derive(Clone)]
pub(super) struct Hands {
    pub app: Option<App>,
    pub pages: Pages,
    /// 用户拖进来或者贴进来的，不用再问能不能看。
    pub given: Vec<PathBuf>,
    /// 用户说过放手做，不用一处一处问。
    pub free: bool,
    pub code: Codes,
}

/// 正在做的应用的语言服务器，第一次用到时才启动，换了应用就换一个。
#[derive(Clone, Default)]
pub(super) struct Codes(Arc<Mutex<Option<(PathBuf, Arc<Code>)>>>);

impl Codes {
    fn of(&self, app: &App) -> Result<Arc<Code>, String> {
        let mut now = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match &*now {
            Some((root, code)) if root == app.root() => Ok(code.clone()),
            _ => {
                let code = Arc::new(Code::start(&process::tool("x"), app.root())?);
                *now = Some((app.root().into(), code.clone()));
                Ok(code)
            }
        }
    }
}

/// 在别的线程里做一件要等的事。
async fn away<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| format!("做的时候出错：{e}"))?
}

/// 工具的结果：文字，可能还有图。
pub(super) struct Seen {
    pub text: String,
    pub pictures: Vec<Input>,
}

impl From<String> for Seen {
    fn from(text: String) -> Self {
        Self { text, pictures: Vec::new() }
    }
}

/// 会改源码的工具。
pub(super) const WRITES: [&str; 3] = ["write_file", "edit_file", "delete_file"];

impl Hands {
    /// 用户电脑上的一个地方，以及用户同意过没有。
    pub fn place(&self, path: &str, write: bool) -> Result<(PathBuf, bool), String> {
        if let (false, Ok(full)) = (write, computer::given(path)) {
            if self.given.iter().any(|g| full.starts_with(g)) {
                return Ok((full, true));
            }
        }
        let full = computer::real(path)?;
        // 试运行时练习用的文件夹是我们自己建的，里面没有用户的东西。
        let ours = full.starts_with(crate::settings::home().join("practice"));
        let yes = self.free || ours || Grants::load().allows(&full, write);
        Ok((full, yes))
    }

    fn see(&self, path: &str) -> Result<PathBuf, String> {
        match self.place(path, false)? {
            (full, true) => Ok(full),
            (full, false) => Err(format!("用户还没有同意看 {}，先跳过，在回答里说明", full.display())),
        }
    }

    /// 用一个工具。不归这里管的返回 `None`。
    pub async fn use_tool(&self, name: &str, input: &Value) -> Option<Result<Seen, String>> {
        let known = WRITES.contains(&name) || READS.contains(&name);
        if !known {
            return None;
        }
        Some(self.known(name, input).await)
    }

    async fn known(&self, name: &str, input: &Value) -> Result<Seen, String> {
        let app = || self.app.as_ref().ok_or("还没有打开应用，先用 open_app");
        let text = match name {
            "list_files" => {
                parse::<Nothing>(input)?;
                file_list(app()?)
            }
            "read_file" => app()?.read(&parse::<PathOnly>(input)?.path)?,
            "search_files" => app()?.search(&parse::<Search>(input)?.text)?,
            "find_code" => {
                let i = parse::<FindCode>(input)?;
                let (codes, app) = (self.code.clone(), app()?.clone());
                away(move || {
                    let code = codes.of(&app)?;
                    let (line, name) = match (i.line, i.name) {
                        _ if i.action == "outline" => return code.outline(&i.path),
                        (Some(line), Some(name)) => (line, name),
                        _ => return Err("要写 line 和 name".into()),
                    };
                    match i.action.as_str() {
                        "definition" => code.definition(&i.path, line, &name),
                        "references" => code.references(&i.path, line, &name),
                        "implementations" => code.implementations(&i.path, line, &name),
                        "about" => code.about(&i.path, line, &name),
                        other => Err(format!("没有 {other}，只有 definition、references、implementations、about、outline")),
                    }
                })
                .await?
            }
            "write_file" => {
                let i = parse::<WriteFile>(input)?;
                shows_only(&i.path, &i.content)?;
                app()?.write(&i.path, &i.content)?;
                format!("写好了 {}。", i.path)
            }
            "edit_file" => {
                let i = parse::<EditFile>(input)?;
                shows_only(&i.path, &i.new)?;
                app()?.edit(&i.path, &i.old, &i.new)?;
                format!("改好了 {}。", i.path)
            }
            "delete_file" => {
                let i = parse::<PathOnly>(input)?;
                app()?.delete(&i.path)?;
                format!("删掉了 {}。", i.path)
            }
            "read_manual" => {
                let i = parse::<ReadManual>(input)?;
                let found = MANUALS.iter().find(|(name, _)| *name == i.name);
                let names = || MANUALS.map(|m| m.0).join("、");
                found.ok_or_else(|| format!("没有这一本，有的是 {}", names()))?.1.to_string()
            }
            "use_skill" => {
                let i = parse::<UseSkill>(input)?;
                skills::read(&i.name, i.file.as_deref())?
            }
            "search_web" => web::search(&self.pages, &parse::<Words>(input)?.words).await?,
            "read_web" => web::read(&self.pages, &parse::<Url>(input)?.url).await?,
            "list_folder" => computer::list(&self.see(&parse::<PathOnly>(input)?.path)?)?,
            "read_computer_file" => {
                let i = parse::<ReadComputerFile>(input)?;
                let path = self.see(&i.path)?;
                match computer::read(&path)? {
                    Content::Text(text) => text,
                    Content::Pdf if i.picture => {
                        let about = path.display().to_string();
                        let all = away(move || computer::pdf_pictures(&path, i.pages.as_deref())).await?;
                        let picture =
                            |(n, data)| Input::Picture { about: format!("{about} 第 {n} 页"), data };
                        return Ok(Seen {
                            text: "图在后面。".into(),
                            pictures: all.into_iter().map(picture).collect(),
                        });
                    }
                    Content::Pdf => away(move || computer::pdf_text(&path, i.pages.as_deref())).await?,
                    Content::Picture(data) => {
                        let picture = Input::Picture { about: path.display().to_string(), data };
                        return Ok(Seen { text: "图在后面。".into(), pictures: vec![picture] });
                    }
                }
            }
            "search_folder" => {
                let i = parse::<SearchFolder>(input)?;
                let path = self.see(&i.path)?;
                away(move || computer::search(&path, &i.text)).await?
            }
            other => return Err(format!("没有名叫 {other} 的工具")),
        };
        Ok(text.into())
    }
}

pub(super) fn file_list(app: &App) -> String {
    app.files().iter().map(|(p, n)| format!("{p}（{n} 字节）\n")).collect()
}
