//! 上网查资料。用看不见的浏览器窗口打开，和人自己去看一样，跟着系统的代理走。

use reqwest::Url;
use serde_json::Value;

use crate::screen::{Pages, Which};

const MAX: usize = 30_000;

/// 看网页的窗口只有一个，几个帮手要轮流用。
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 搜一下，返回标题、网址和摘要。
pub async fn search(pages: &Pages, words: &str) -> Result<String, String> {
    let url = Url::parse_with_params("https://www.bing.com/search", [("q", words)])
        .map_err(|e| e.to_string())?;
    let _one = ONE.lock().await;
    pages.visit(url.as_str()).await?;
    let found = pages.script(Which::Web, FOUND).await?;
    let mut out = String::new();
    for hit in found.as_array().into_iter().flatten() {
        let get = |k: &str| hit[k].as_str().unwrap_or("").trim().replace('\n', " ");
        out.push_str(&format!("{}\n{}\n{}\n\n", get("title"), get("url"), get("text")));
    }
    if out.is_empty() {
        return Err("没有搜到，或者搜索网站要求人来验证。换个说法，或者直接用 read_web 打开网址".into());
    }
    Ok(out)
}

/// 搜索结果里的链接要绕一下，真正的网址在参数 `u` 里。
const FOUND: &str = r#"[...document.querySelectorAll('#b_results > li.b_algo')].slice(0, 10).map(li => {
    const a = li.querySelector('h2 a');
    let url = a ? a.href : '';
    try {
        const u = new URL(url).searchParams.get('u');
        if (u && u.startsWith('a1')) url = atob(u.slice(2).replace(/-/g, '+').replace(/_/g, '/'));
    } catch {}
    const p = li.querySelector('.b_caption p, p');
    return {title: a ? a.textContent : '', url, text: p ? p.textContent : ''};
})"#;

/// 读一个网页的文字。
pub async fn read(pages: &Pages, url: &str) -> Result<String, String> {
    let url = public(url)?;
    let _one = ONE.lock().await;
    pages.visit(url.as_str()).await?;
    // 很多网页加载完以后还要过一会儿才有内容。
    let mut text = String::new();
    for wait in [300, 1200, 2500] {
        tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
        text = match pages.script(Which::Web, TEXT).await? {
            Value::String(text) => text,
            _ => String::new(),
        };
        if text.chars().count() > 400 {
            break;
        }
    }
    if text.trim().is_empty() {
        return Err("这个网页没有文字，可能要登录，或者不让程序读".into());
    }
    if text.chars().count() > MAX {
        text = text.chars().take(MAX).collect::<String>() + "\n（太长，后面的省略了）";
    }
    Ok(text)
}

const TEXT: &str = r#"(() => {
    const main = document.querySelector('main, article, [role=main]');
    const text = main && main.innerText.length > 400 ? main.innerText : document.body.innerText;
    return location.href + '\n' + document.title + '\n\n' + text.replace(/\n{3,}/g, '\n\n');
})()"#;

/// 只去公开的网站，不碰这台电脑和局域网里的东西：网址可能是别的网页教它打开的。
pub fn public(url: &str) -> Result<Url, String> {
    let url = Url::parse(url.trim()).map_err(|_| format!("`{url}` 不是网址"))?;
    let no = |why: &str| Err(format!("不能打开 {url}：{why}"));
    if !matches!(url.scheme(), "https" | "http") {
        return no("只能打开 http 和 https");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return no("网址里带着用户名或密码");
    }
    let host = url.host_str().unwrap_or("").trim_matches(['[', ']']).trim_end_matches('.');
    let inside = match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
        }
        Ok(std::net::IpAddr::V6(_)) => true,
        Err(_) => !host.contains('.') || host.ends_with(".local") || host.ends_with(".localhost"),
    };
    if inside {
        return no("它在这台电脑或者局域网里");
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public() {
        assert!(public("https://example.com/a?b=1").is_ok());
        assert!(public("http://8.8.8.8/").is_ok());
        for bad in [
            "http://127.0.0.1:8080/",
            "http://localhost/",
            "http://192.168.1.1/",
            "http://10.0.0.2/",
            "http://[::1]/",
            "http://2130706433/",
            "http://router/",
            "http://nas.local/",
            "file:///C:/a.txt",
            "https://me:pw@example.com/",
            "javascript:alert(1)",
        ] {
            assert!(public(bad).is_err(), "{bad}");
        }
    }
}
