//! 不用问用户的那些工具，智能体自己和帮手共用。

use std::path::PathBuf;

use serde_json::Value;

use super::{shows_only, tools::*};
use crate::{
    apps::App,
    computer::{self, Content, Grants},
    model::Input,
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
        let yes = self.free || Grants::load().allows(&full, write);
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
                let path = self.see(&parse::<PathOnly>(input)?.path)?;
                match computer::read(&path)? {
                    Content::Text(text) => text,
                    Content::Picture(data) => {
                        let picture = Input::Picture { about: path.display().to_string(), data };
                        return Ok(Seen { text: "图在后面。".into(), pictures: vec![picture] });
                    }
                }
            }
            "search_folder" => {
                let i = parse::<SearchFolder>(input)?;
                let path = self.see(&i.path)?;
                let work = tokio::task::spawn_blocking(move || computer::search(&path, &i.text));
                work.await.map_err(|e| format!("找的时候出错：{e}"))??
            }
            other => return Err(format!("没有名叫 {other} 的工具")),
        };
        Ok(text.into())
    }
}

pub(super) fn file_list(app: &App) -> String {
    app.files().iter().map(|(p, n)| format!("{p}（{n} 字节）\n")).collect()
}
