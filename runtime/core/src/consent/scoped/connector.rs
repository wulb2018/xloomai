use super::*;
/// Verified public metadata, never bearer tokens, cookies or passwords.
/// Server must identify the authenticated endpoint, not a display label.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Tool<'a> {
    pub server: &'a str,
    pub credential_generation: i64,
    pub target: &'a str,
    pub transport: &'a str,
    pub name: &'a str,
    pub declaration: &'a [u8],
    pub verified: bool,
    pub sensitive: bool,
}
impl Tool<'_> {
    pub(super) fn scope(&self) -> io::Result<Scope> {
        if !self.verified
            || self.sensitive
            || self.credential_generation < 1
            || ![self.server, self.target, self.transport, self.name]
                .into_iter()
                .all(valid)
            || self.declaration.is_empty()
            || self.declaration.len() > 1 << 20
        {
            return Err(deny());
        }
        Ok(Scope {
            provider: Provider::Connector,
            operation: "call-tool",
            capability: "connector-tool-v1",
            object: digest(json!([
                self.server,
                self.credential_generation,
                self.target,
                self.transport,
                self.name,
                sha256::hex(self.declaration)
            ])),
            directory: None,
            limits: json!([self.credential_generation, sha256::hex(self.declaration)]),
            display: PathBuf::new(),
        })
    }
}
/// Implement only on a trusted, authenticated transport. Never reconnect,
/// redirect or retry under a different identity within an invocation.
pub trait Connector {
    /// Recheck the live session and classify this specific request.
    fn inspect(&self, name: &str, arguments: &Value) -> io::Result<Tool<'_>>;
    /// Must compare expected against the pinned live session, enforce host
    /// network policy and stop on cancellation. Return only after cleanup.
    fn dispatch(
        &self,
        expected: Tool<'_>,
        arguments: &Value,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<Value>;
}
impl Book {
    /// Single synchronous dispatch. This does not install a network grant.
    pub fn call_tool(
        &self,
        n: i64,
        s: &Subject<'_>,
        session: &dyn Connector,
        name: &str,
        arguments: &Value,
    ) -> io::Result<Value> {
        self.validate(s)?;
        if self.provider != Provider::Connector || !valid(name) {
            return Err(deny());
        }
        let current = session.inspect(name, arguments)?;
        if current.name != name {
            return Err(deny());
        }
        let scope = current.scope()?;
        let flight = self.enter(n, s, &scope)?;
        if flight.stop.stopped() {
            return Err(deny());
        }
        let result = session.dispatch(current, arguments, &|| flight.stop.stopped());
        if flight.stop.stopped() {
            return Err(deny());
        }
        result
    }
}
