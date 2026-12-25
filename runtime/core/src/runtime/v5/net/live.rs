//! 边收边读的回答（net.md 第 5 节）。正文在 `next` 时才从网络收，读得慢时对方自然会停下来。
use super::*;
use dial::{Ask, Job};
use http_body_util::BodyExt;
use hyper::body::{Bytes, Incoming};
use secret::Veil;
use std::collections::VecDeque;
use tokio::sync::OwnedMutexGuard;
use tokio::time::timeout;

/// 一块最多这么大。
const PART: usize = 64 << 10;

pub(super) struct Flow {
    reading: Arc<tokio::sync::Mutex<Reading>>,
    /// 最多等多久没有新内容。
    limit: Duration,
    job: Job,
}

struct Reading {
    /// 收完、断开以后没有。
    body: Option<Incoming>,
    broken: bool,
    veil: Veil,
    ready: VecDeque<Bytes>,
}

pub(super) type Part = Result<Option<Bytes>, Failure>;

impl Flow {
    pub(super) fn stop(&self) {
        self.job.stop()
    }
    /// 等下一块。另一个 `next` 正在等时为空。
    pub(super) async fn next(&self) -> Option<(Part, Turn)> {
        let mut turn = Turn(self.reading.clone().try_lock_owned().ok()?);
        let part = turn.0.next(self.limit).await;
        Some((part, turn))
    }
}

/// 轮到谁读。拿着它时别的 `next` 进不来。
pub(super) struct Turn(OwnedMutexGuard<Reading>);
impl Turn {
    /// 不会再从网络上收到东西了。
    pub(super) fn over(&self) -> bool {
        self.0.body.is_none()
    }
    pub(super) fn put_back(mut self, part: Bytes) {
        self.0.ready.push_front(part)
    }
}

impl Reading {
    async fn next(&mut self, limit: Duration) -> Part {
        loop {
            if let Some(part) = self.ready.pop_front() {
                return Ok(Some(part));
            }
            let Some(body) = &mut self.body else {
                return if self.broken {
                    Err(Failure::Closed)
                } else {
                    Ok(None)
                };
            };
            let frame = timeout(limit, body.frame()).await;
            let mut more = match frame.map_err(|_| Failure::Timeout)? {
                // 不是正文的是尾部的头部，不给程序。
                Some(Ok(frame)) => match frame.into_data() {
                    Ok(data) => self.veil.pass(data),
                    Err(_) => continue,
                },
                end => {
                    self.broken = end.is_some();
                    self.body = None;
                    self.veil.rest()
                }
            };
            while !more.is_empty() {
                let part = more.split_to(PART.min(more.len()));
                self.ready.push_back(part);
            }
        }
    }
}

/// 收到状态码和头部就返回。`follow`：只读，跟随重定向。
pub(super) async fn open(
    mut req: Request,
    follow: bool,
    allow: &Allowed<'_>,
) -> Result<(u16, Headers, Flow), Failure> {
    if follow && req.method != Method::GET {
        return Err(Failure::NotRead);
    }
    let limit = req.timeout;
    let headers = std::mem::take(&mut req.headers);
    let Admitted { url, host, filled } = allow.admit(&req.url, headers, limit).await?;
    let sent = send(req, follow, url, host, filled.headers, allow).await;
    let (head, flow) = match sent {
        Ok((head, body, job)) => (Ok(head), Some((body, job))),
        Err(e) => (Err(e), None),
    };
    // 头部和错误里的 key 和 `Http` 一样遮住。
    let mut head = head;
    secret::mask(&mut head, &filled.secrets);
    let (head, Some((body, job))) = (head?, flow) else {
        return Err(Failure::Closed);
    };
    let reading = Reading {
        body: Some(body),
        broken: false,
        veil: Veil::new(filled.secrets),
        ready: VecDeque::new(),
    };
    let flow = Flow {
        reading: Arc::new(tokio::sync::Mutex::new(reading)),
        limit,
        job,
    };
    Ok((head.status, head.headers, flow))
}

pub(super) async fn send(
    req: Request,
    follow: bool,
    mut url: Url,
    mut host: String,
    mut headers: Vec<(String, header::HeaderValue)>,
    allow: &Allowed<'_>,
) -> Result<(Response, Incoming, Job), Failure> {
    let mut body = Bytes::from(req.body);
    for hop in 0..=5 {
        let ask = Ask {
            url: &url,
            method: &req.method,
            headers: &headers,
            body: body.clone(),
        };
        let (res, job) = ask.send(req.timeout, allow.permit).await?;
        let status = res.status().as_u16();
        if follow && hop < 5 {
            if let Some((next, there)) = allow.redirect(status, res.headers(), &url, &host)? {
                if next.origin() != url.origin() {
                    headers.clear();
                    body.clear()
                }
                (url, host) = (next, there);
                continue;
            }
        }
        let head = Response {
            status,
            headers: listed(res.headers()),
            body: vec![],
        };
        return Ok((head, res.into_body(), job));
    }
    unreachable!()
}
