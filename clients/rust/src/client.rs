//! The client: one `reqwest` connection pool, shared by every copy.

use crate::error::{Error, Result};
use crate::events::{to_event, Event, SseParser};
use crate::models::*;
use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The live feed of a run, as [`Client::events`] gives it.
pub type EventStream = Pin<Box<dyn Stream<Item = Result<Event>> + Send + 'static>>;

/// How a call that may safely be made again is tried again: the `GET`s
/// (and a signal sent with its own id), when the server cannot be reached
/// or answers 503. A `POST` that begins or changes something is never sent
/// twice.
#[derive(Debug, Clone)]
pub struct RetryPolicy {
    /// How many times a call is tried again (0: never).
    pub max_retries: u32,
    /// The wait before the first retry; doubled each time.
    pub initial_backoff: Duration,
    /// The longest wait between two tries.
    pub max_backoff: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        RetryPolicy {
            max_retries: 3,
            initial_backoff: Duration::from_millis(200),
            max_backoff: Duration::from_secs(5),
        }
    }
}

impl RetryPolicy {
    /// Never try again.
    pub fn none() -> Self {
        RetryPolicy {
            max_retries: 0,
            ..Default::default()
        }
    }

    fn backoff(&self, attempt: u32) -> Duration {
        let base = self
            .initial_backoff
            .saturating_mul(1u32.checked_shl(attempt.min(16)).unwrap_or(u32::MAX))
            .min(self.max_backoff);
        // Up to a quarter more, so that many clients do not come back at once.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        base + base.mul_f64(f64::from(nanos % 1000) / 4000.0)
    }
}

/// How a run's feed is followed.
#[derive(Debug, Clone)]
pub struct EventsOptions {
    /// Take the feed up again when the connection is lost before the run
    /// ends (the events already given are not given twice).
    pub reconnect: bool,
    /// How many times in a row it is taken up again before giving up.
    pub max_reconnects: u32,
    /// A feed that says nothing for this long is taken to be lost. The
    /// server sends a keep-alive about every ten seconds.
    pub idle_timeout: Duration,
    /// Start after this event (its id): the events up to it are skipped.
    pub after: u64,
}

impl Default for EventsOptions {
    fn default() -> Self {
        EventsOptions {
            reconnect: true,
            max_reconnects: 8,
            idle_timeout: Duration::from_secs(45),
            after: 0,
        }
    }
}

/// Builds a [`Client`] with settings other than the defaults.
#[derive(Debug)]
pub struct ClientBuilder {
    base: String,
    timeout: Duration,
    connect_timeout: Duration,
    retry: RetryPolicy,
    user_agent: String,
    no_proxy: bool,
    token: Option<String>,
    role: Option<String>,
    tenant: Option<String>,
    http: Option<reqwest::Client>,
}

impl ClientBuilder {
    /// How long a call may take, body included (not the event feed). Default 30s.
    pub fn timeout(mut self, d: Duration) -> Self {
        self.timeout = d;
        self
    }

    /// How long connecting may take. Default 5s.
    pub fn connect_timeout(mut self, d: Duration) -> Self {
        self.connect_timeout = d;
        self
    }

    /// How safe calls are tried again.
    pub fn retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    pub fn user_agent(mut self, ua: impl Into<String>) -> Self {
        self.user_agent = ua.into();
        self
    }

    /// Ignore the proxy the environment names (`HTTPS_PROXY`...): for a
    /// Leash server beside the application, on its network.
    pub fn no_proxy(mut self) -> Self {
        self.no_proxy = true;
        self
    }

    /// The bearer token: the server's `LEASH_TOKEN`.
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    /// The role the application acts as (`as`).
    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    /// The tenant every call is for (`X-Leash-Tenant`).
    pub fn tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }

    /// Use this `reqwest` client (its pool, its TLS, its proxy); the
    /// timeouts and proxy settings of this builder are then its own.
    pub fn http_client(mut self, http: reqwest::Client) -> Self {
        self.http = Some(http);
        self
    }

    pub fn build(self) -> Result<Client> {
        let base = self.base.trim_end_matches('/').to_string();
        let parsed =
            reqwest::Url::parse(&base).map_err(|e| Error::InvalidUrl(format!("{base}: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(Error::InvalidUrl(format!(
                "{base}: the scheme must be http or https"
            )));
        }
        let http = match self.http {
            Some(h) => h,
            None => {
                let mut b = reqwest::Client::builder()
                    .connect_timeout(self.connect_timeout)
                    .user_agent(self.user_agent)
                    .tcp_nodelay(true);
                if self.no_proxy {
                    b = b.no_proxy();
                }
                b.build()?
            }
        };
        Ok(Client {
            inner: Arc::new(Inner {
                http,
                base,
                timeout: self.timeout,
                retry: self.retry,
            }),
            token: self.token.map(Arc::from),
            role: self.role,
            tenant: self.tenant,
        })
    }
}

#[derive(Debug)]
struct Inner {
    http: reqwest::Client,
    base: String,
    timeout: Duration,
    retry: RetryPolicy,
}

/// A client of one Leash server (`leash serve`). Cheap to clone: copies
/// share one connection pool. [`Client::with_token`], [`Client::as_role`]
/// and [`Client::for_tenant`] give a copy that acts otherwise.
///
/// ```no_run
/// # async fn demo() -> leash_client::Result<()> {
/// use leash_client::{Client, StartRun};
/// use serde_json::json;
///
/// let leash = Client::new("http://leash:7700")?
///     .with_token(std::env::var("LEASH_TOKEN").unwrap_or_default())
///     .as_role("owner");
/// let run = leash.start(StartRun::new("reply").inputs(json!({"name": "Ann"}))).await?;
/// let status = leash.wait_until_done_or_waiting(&run.id, std::time::Duration::from_secs(60)).await?;
/// for q in &status.pending {
///     leash.answer(&run.id, &q.id, "approve", None).await?;
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct Client {
    inner: Arc<Inner>,
    token: Option<Arc<str>>,
    role: Option<String>,
    tenant: Option<String>,
}

/// One call, as it is sent.
struct Call<'a> {
    method: Method,
    path: String,
    query: Vec<(&'static str, String)>,
    body: Option<Value>,
    /// Sent again when the server cannot be reached or says 503.
    retry: bool,
    /// The tenant it is for, if it is a route of a tenant.
    tenant: Option<&'a str>,
    /// A 503 is an answer, not a reason to try again (`/ready`).
    keep_503: bool,
    idempotency_key: Option<&'a str>,
}

impl<'a> Call<'a> {
    fn new(method: Method, path: String) -> Self {
        Call {
            method,
            path,
            query: vec![],
            body: None,
            retry: false,
            tenant: None,
            keep_503: false,
            idempotency_key: None,
        }
    }
}

impl Client {
    /// A client of the server at `base_url` (`http://127.0.0.1:7700`, or a
    /// member of a workspace: `http://host:7700/members/care`), with the
    /// defaults.
    pub fn new(base_url: impl Into<String>) -> Result<Self> {
        Self::builder(base_url).build()
    }

    /// A builder, to set timeouts, retries, a proxy.
    pub fn builder(base_url: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            base: base_url.into(),
            timeout: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(5),
            retry: RetryPolicy::default(),
            user_agent: format!("leash-client/{}", env!("CARGO_PKG_VERSION")),
            no_proxy: false,
            token: None,
            role: None,
            tenant: None,
            http: None,
        }
    }

    /// This client, presenting this bearer token (the server's `LEASH_TOKEN`).
    /// An empty token is none.
    pub fn with_token(&self, token: impl Into<String>) -> Self {
        let t: String = token.into();
        Client {
            token: (!t.is_empty()).then(|| Arc::from(t)),
            ..self.clone()
        }
    }

    /// This client, acting as this role of the program (`as`): the role
    /// that starts runs, watches them, answers and stops them.
    pub fn as_role(&self, role: impl Into<String>) -> Self {
        Client {
            role: Some(role.into()),
            ..self.clone()
        }
    }

    /// This client, for one tenant: every route of the program is that
    /// tenant's (`X-Leash-Tenant`).
    pub fn for_tenant(&self, tenant: impl Into<String>) -> Self {
        Client {
            tenant: Some(tenant.into()),
            ..self.clone()
        }
    }

    /// The server's address, as given.
    pub fn base_url(&self) -> &str {
        &self.inner.base
    }

    /// The role this client acts as.
    pub fn role(&self) -> Option<&str> {
        self.role.as_deref()
    }

    // ---- probes ----

    /// `GET /health`: the process answers. Needs no token.
    pub async fn health(&self) -> Result<Health> {
        let mut c = Call::new(Method::GET, "/health".into());
        c.retry = true;
        self.json(c).await
    }

    /// `GET /ready`: whether the program is loaded, its transport connected
    /// and the migration pass done. A server still starting is an `Ok` with
    /// `ready: false` and what it waits for. Needs no token.
    pub async fn ready(&self) -> Result<Readiness> {
        let mut c = Call::new(Method::GET, "/ready".into());
        c.retry = true;
        c.keep_503 = true;
        let (status, body) = self.execute(&c).await?;
        if status != 200 && status != 503 {
            return Err(api_error(status, &body));
        }
        let mut r: Readiness = decode(&body)?;
        r.ready = status == 200;
        Ok(r)
    }

    // ---- the program ----

    /// `GET /workflows`: what the program can start.
    pub async fn workflows(&self) -> Result<Workflows> {
        let mut c = self.tenant_call(Method::GET, "/workflows".into(), None);
        c.retry = true;
        self.json(c).await
    }

    // ---- runs ----

    /// `POST /runs`: begins a run of `workflow` with these inputs, as the
    /// client's role, and gives its id. An unknown workflow, a missing or
    /// wrong input, a role that may not run it are refused at once (400,
    /// 403), before a run exists.
    pub async fn start_run(&self, workflow: &str, inputs: impl Serialize) -> Result<RunId> {
        Ok(self.start(StartRun::new(workflow).inputs(inputs)).await?.id)
    }

    /// `POST /runs`, with everything a run can be begun with: context,
    /// tenant, the person who started it.
    pub async fn start(&self, run: StartRun) -> Result<Started> {
        let mut body = json!({
            "inputs": if run.inputs.is_null() { json!({}) } else { run.inputs },
            "context": if run.context.is_null() { json!({}) } else { run.context },
        });
        if let Some(w) = run.workflow {
            body["workflow"] = json!(w);
        }
        if let Some(r) = run.role.as_deref().or(self.role.as_deref()) {
            body["as"] = json!(r);
        }
        if let Some(w) = run.who {
            body["who"] = json!(w);
        }
        let mut c = self.tenant_call(Method::POST, "/runs".into(), run.tenant.as_deref());
        c.body = Some(body);
        c.retry = run.key.is_some();
        c.idempotency_key = run.key.as_deref();
        self.json(c).await
    }

    /// `GET /runs/{id}`: where the run stands, its steps, its open
    /// questions, its cost; its output once done.
    pub async fn run(&self, id: impl AsRef<str>) -> Result<RunStatus> {
        let mut c = self.tenant_call(Method::GET, format!("/runs/{}", seg(id.as_ref())), None);
        c.retry = true;
        self.with_role_query(&mut c);
        self.json(c).await
    }

    /// `GET /runs`: the runs the client's role may watch, the oldest first.
    pub async fn runs(&self, filter: RunsFilter) -> Result<Vec<RunSummary>> {
        let mut c = self.tenant_call(Method::GET, "/runs".into(), None);
        c.retry = true;
        self.with_role_query(&mut c);
        if let Some(s) = filter.state {
            c.query.push(("state", s.as_str().to_string()));
        }
        if let Some(n) = filter.called {
            c.query.push(("called", n));
        }
        Ok(self.json::<RunsList>(c).await?.runs)
    }

    /// `POST /runs/{id}/answers`: answers a question the run put to the
    /// client's role (`approve`, `reject`, ... one of its `choices`), and
    /// the run goes on.
    pub async fn answer(
        &self,
        run: impl AsRef<str>,
        ask: &str,
        answer: &str,
        value: Option<Value>,
    ) -> Result<()> {
        let mut a = Answer::new(ask, answer);
        a.value = value;
        self.answer_with(run, a).await
    }

    /// `POST /runs/{id}/answers`, with everything an answer can say.
    pub async fn answer_with(&self, run: impl AsRef<str>, a: Answer) -> Result<()> {
        let mut body = json!({"ask": a.ask, "answer": a.answer});
        if let Some(v) = a.value {
            body["value"] = v;
        }
        if let Some(e) = a.edits {
            body["edits"] = e;
        }
        if let Some(r) = a.role.as_deref().or(self.role.as_deref()) {
            body["as"] = json!(r);
        }
        if let Some(w) = a.who {
            body["who"] = json!(w);
        }
        if a.always {
            body["always"] = json!(true);
            if let Some(w) = a.when {
                body["when"] = json!(w);
            }
        }
        let path = format!("/runs/{}/answers", seg(run.as_ref()));
        let c = self.tenant_call(Method::POST, path, None);
        let _: Value = self
            .json(Call {
                body: Some(body),
                ..c
            })
            .await?;
        Ok(())
    }

    /// `POST /runs/{id}/cancel`: tells the run to stop. The answer is the
    /// run: `cancelled`, or still `cancelling: true` when whoever plays it
    /// has yet to get there. A run that had ended is a 409.
    pub async fn cancel(&self, run: impl AsRef<str>, reason: &str) -> Result<RunStatus> {
        self.cancel_with(run, reason, false).await
    }

    /// The same; with `spawned`, the runs it began with `spawn` are told
    /// too, and theirs (their ids are in [`RunStatus::spawned`]).
    pub async fn cancel_with(
        &self,
        run: impl AsRef<str>,
        reason: &str,
        spawned: bool,
    ) -> Result<RunStatus> {
        let mut body = json!({"reason": reason});
        if let Some(r) = &self.role {
            body["as"] = json!(r);
        }
        if spawned {
            body["spawned"] = json!(true);
        }
        let path = format!("/runs/{}/cancel", seg(run.as_ref()));
        let c = self.tenant_call(Method::POST, path, None);
        self.json(Call {
            body: Some(body),
            ..c
        })
        .await
    }

    /// `POST /runs/{id}/pause`: the run does nothing new until it is resumed.
    /// The answer is the run, with what holds it in [`RunStatus::paused`].
    pub async fn pause(&self, run: impl AsRef<str>, reason: &str) -> Result<RunStatus> {
        let path = format!("/runs/{}/pause", seg(run.as_ref()));
        self.told(path, json!({"reason": reason})).await
    }

    /// `POST /runs/{id}/resume`: it goes on from where it was, unless
    /// something else holds it too ([`RunStatus::paused`] says what).
    pub async fn resume(&self, run: impl AsRef<str>) -> Result<RunStatus> {
        let path = format!("/runs/{}/resume", seg(run.as_ref()));
        self.told(path, json!({})).await
    }

    /// `POST /runs/{id}/tell`: says something to the agents at work in the
    /// run, or to the one of the task `step`. It is read before the next turn;
    /// [`RunStatus::told`] says by whom. With no agent at work: a 409.
    pub async fn tell(
        &self,
        run: impl AsRef<str>,
        text: &str,
        step: Option<&str>,
    ) -> Result<RunStatus> {
        let path = format!("/runs/{}/tell", seg(run.as_ref()));
        let mut body = json!({"text": text});
        if let Some(s) = step {
            body["step"] = json!(s);
        }
        self.told(path, body).await
    }

    /// `POST /pause`: every run of the program, or of one workflow, waits.
    /// Runs that begin meanwhile wait at their first step. Gives what is
    /// paused.
    pub async fn pause_all(&self, workflow: Option<&str>, reason: &str) -> Result<Vec<Paused>> {
        let mut body = json!({"reason": reason});
        if let Some(w) = workflow {
            body["workflow"] = json!(w);
        }
        self.brake("/pause", body).await
    }

    /// `POST /resume`: lets go of what [`Client::pause_all`] paused. Gives what
    /// is still paused.
    pub async fn resume_all(&self, workflow: Option<&str>) -> Result<Vec<Paused>> {
        let mut body = json!({});
        if let Some(w) = workflow {
            body["workflow"] = json!(w);
        }
        self.brake("/resume", body).await
    }

    async fn brake(&self, path: &str, body: Value) -> Result<Vec<Paused>> {
        #[derive(serde::Deserialize)]
        struct Said {
            #[serde(default)]
            paused: Vec<Paused>,
        }
        let said: Said = self.told(path.to_string(), body).await?;
        Ok(said.paused)
    }

    /// A `POST` that says who says it.
    async fn told<T: serde::de::DeserializeOwned>(
        &self,
        path: String,
        mut body: Value,
    ) -> Result<T> {
        if let Some(r) = &self.role {
            body["as"] = json!(r);
        }
        let c = self.tenant_call(Method::POST, path, None);
        self.json(Call {
            body: Some(body),
            ..c
        })
        .await
    }

    /// Polls the run until it is done, failed, cancelled, held, paused, or waits
    /// for something from outside (a person, a signal, a time): what an
    /// application acts on. Gives [`Error::Timeout`] after `timeout`.
    pub async fn wait_until_done_or_waiting(
        &self,
        id: impl AsRef<str>,
        timeout: Duration,
    ) -> Result<RunStatus> {
        self.wait_until(id, timeout, |s| s.state.is_settled()).await
    }

    /// Polls the run until it has ended (done, failed or cancelled).
    pub async fn wait_until_ended(
        &self,
        id: impl AsRef<str>,
        timeout: Duration,
    ) -> Result<RunStatus> {
        self.wait_until(id, timeout, |s| s.state.is_ended()).await
    }

    /// Polls the run until `done` says so of its status.
    pub async fn wait_until(
        &self,
        id: impl AsRef<str>,
        timeout: Duration,
        mut done: impl FnMut(&RunStatus) -> bool,
    ) -> Result<RunStatus> {
        let id = id.as_ref();
        let began = Instant::now();
        let mut every = Duration::from_millis(100);
        loop {
            let s = self.run(id).await?;
            if done(&s) {
                return Ok(s);
            }
            if began.elapsed() >= timeout {
                return Err(Error::Timeout {
                    run: id.to_string(),
                    state: s.state.to_string(),
                    waited: began.elapsed(),
                });
            }
            tokio::time::sleep(every.min(timeout.saturating_sub(began.elapsed()))).await;
            every = (every * 3 / 2).min(Duration::from_secs(2));
        }
    }

    // ---- the live feed ----

    /// `GET /runs/{id}/events`: the run's live feed, from its first event,
    /// ending when the run does. A lost connection is taken up again
    /// without giving an event twice ([`EventsOptions`]).
    pub fn events(&self, id: impl AsRef<str>) -> EventStream {
        self.events_with(id, EventsOptions::default())
    }

    /// The feed, followed as `options` says.
    pub fn events_with(&self, id: impl AsRef<str>, options: EventsOptions) -> EventStream {
        let feed = Feed {
            client: self.clone(),
            run: id.as_ref().to_string(),
            last_id: options.after,
            options,
            body: None,
            parser: SseParser::default(),
            tokens_seen: 0,
            tokens_skip: 0,
            queue: VecDeque::new(),
            finished: false,
            failures: 0,
        };
        Box::pin(futures_util::stream::unfold(feed, |mut f| async move {
            f.next().await.map(|e| (e, f))
        }))
    }

    // ---- signals ----

    /// `POST /signals`: something happened outside. Every workflow that
    /// begins on the signal begins a run, and runs that wait for it go on.
    pub async fn signal(&self, name: &str, value: impl Serialize) -> Result<SignalReceipt> {
        self.signal_with(Signal::new(name, value)).await
    }

    /// `POST /signals`, with an id: sent again under the same id (a retry
    /// of a webhook), it begins nothing again, and so it is retried when
    /// the server cannot be reached.
    pub async fn signal_with(&self, s: Signal) -> Result<SignalReceipt> {
        let mut body = json!({"signal": s.name, "value": s.value});
        body["as"] = json!(s.role.as_deref().or(self.role.as_deref()).unwrap_or(""));
        if let Some(id) = &s.id {
            body["id"] = json!(id);
        }
        let mut c = self.tenant_call(Method::POST, "/signals".into(), s.tenant.as_deref());
        c.body = Some(body);
        c.retry = s.id.is_some();
        c.idempotency_key = s.id.as_deref();
        self.json(c).await
    }

    // ---- tenants, rules ----

    /// `GET /tenants`: each tenant, its runs by state, its quota used.
    pub async fn tenants(&self) -> Result<Vec<Tenant>> {
        let mut c = Call::new(Method::GET, "/tenants".into());
        c.retry = true;
        Ok(self.json::<TenantsList>(c).await?.tenants)
    }

    /// `GET /tenants/{id}`.
    pub async fn tenant(&self, id: &str) -> Result<Tenant> {
        let mut c = Call::new(Method::GET, format!("/tenants/{}", seg(id)));
        c.retry = true;
        self.json(c).await
    }

    /// `GET /rules`: the rules the owner can adjust, as set now.
    pub async fn rules(&self) -> Result<Vec<Rule>> {
        let mut c = self.tenant_call(Method::GET, "/rules".into(), None);
        c.retry = true;
        Ok(self.json::<RulesList>(c).await?.rules)
    }

    /// `POST /rules/{name}`: sets a rule to a level (`when`: under a
    /// condition), as the client's role. Gives the rule as now set.
    pub async fn set_rule(
        &self,
        name: &str,
        level: &str,
        when: Option<&str>,
        reason: &str,
    ) -> Result<Value> {
        let mut body =
            json!({"level": level, "reason": reason, "as": self.role.as_deref().unwrap_or("")});
        if let Some(w) = when {
            body["when"] = json!(w);
        }
        let c = self.tenant_call(Method::POST, format!("/rules/{}", seg(name)), None);
        self.json(Call {
            body: Some(body),
            ..c
        })
        .await
    }

    /// `POST /rules/{name}` `{reset: true}`: back to what the code says.
    pub async fn reset_rule(&self, name: &str, reason: &str) -> Result<Value> {
        let body =
            json!({"reset": true, "reason": reason, "as": self.role.as_deref().unwrap_or("")});
        let c = self.tenant_call(Method::POST, format!("/rules/{}", seg(name)), None);
        self.json(Call {
            body: Some(body),
            ..c
        })
        .await
    }

    /// Any other `GET` route of the server (`/schedules`, `/team`,
    /// `/versions`, `/follows`, `/transport`), as JSON, with the client's
    /// token, tenant and role (`?as=`).
    pub async fn get_json(&self, path: &str) -> Result<Value> {
        let path = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        let mut c = self.tenant_call(Method::GET, path, None);
        c.retry = true;
        self.with_role_query(&mut c);
        self.json(c).await
    }

    // ---- the wire ----

    fn tenant_call<'a>(
        &'a self,
        method: Method,
        path: String,
        tenant: Option<&'a str>,
    ) -> Call<'a> {
        let mut c = Call::new(method, path);
        c.tenant = tenant.or(self.tenant.as_deref());
        c
    }

    fn with_role_query(&self, c: &mut Call<'_>) {
        if let Some(r) = &self.role {
            c.query.push(("as", r.clone()));
        }
    }

    fn request(&self, method: Method, path: &str, tenant: Option<&str>) -> reqwest::RequestBuilder {
        let mut headers = HeaderMap::new();
        if let Some(t) = &self.token {
            if let Ok(v) = HeaderValue::from_str(&format!("Bearer {t}")) {
                headers.insert(AUTHORIZATION, v);
            }
        }
        if let Some(t) = tenant {
            if let Ok(v) = HeaderValue::from_str(t) {
                headers.insert("x-leash-tenant", v);
            }
        }
        self.inner
            .http
            .request(method, format!("{}{path}", self.inner.base))
            .headers(headers)
    }

    /// Sends a call, trying a safe one again as the policy says; gives the
    /// status and the body.
    async fn execute(&self, c: &Call<'_>) -> Result<(u16, Bytes)> {
        let policy = &self.inner.retry;
        let mut attempt = 0u32;
        loop {
            let mut rb = self
                .request(c.method.clone(), &c.path, c.tenant)
                .timeout(self.inner.timeout)
                .header(ACCEPT, "application/json");
            if !c.query.is_empty() {
                rb = rb.query(&c.query);
            }
            if let Some(b) = &c.body {
                rb = rb.json(b);
            }
            if let Some(k) = c.idempotency_key {
                rb = rb.header("idempotency-key", k);
            }
            let again = c.retry && attempt < policy.max_retries;
            match rb.send().await {
                Err(e) if again && e.is_connect() => {}
                Err(e) => return Err(e.into()),
                Ok(r) => {
                    let status = r.status().as_u16();
                    if !(status == 503 && again && !c.keep_503) {
                        let body = r.bytes().await?;
                        return Ok((status, body));
                    }
                }
            }
            tokio::time::sleep(policy.backoff(attempt)).await;
            attempt += 1;
        }
    }

    async fn json<T: DeserializeOwned>(&self, c: Call<'_>) -> Result<T> {
        let (status, body) = self.execute(&c).await?;
        if !(200..300).contains(&status) {
            return Err(api_error(status, &body));
        }
        decode(&body)
    }
}

fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    let body = if body.iter().all(u8::is_ascii_whitespace) {
        b"null".as_slice()
    } else {
        body
    };
    serde_json::from_slice(body).map_err(|e| Error::Decode {
        message: e.to_string(),
        body: String::from_utf8_lossy(body).into_owned(),
    })
}

fn api_error(status: u16, body: &[u8]) -> Error {
    let json: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let message = match json.get("error") {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
        None if !body.is_empty() => String::from_utf8_lossy(body).into_owned(),
        None => reqwest::StatusCode::from_u16(status)
            .ok()
            .and_then(|s| s.canonical_reason())
            .unwrap_or("error")
            .to_string(),
    };
    Error::Api {
        status,
        message,
        body: json,
    }
}

/// A segment of a path, with what is not plainly safe in one escaped.
fn seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A run's feed being followed: the connection, what has been given.
struct Feed {
    client: Client,
    run: String,
    options: EventsOptions,
    body: Option<Body>,
    parser: SseParser,
    /// The id of the last journal event given.
    last_id: u64,
    /// Tokens given; on a new connection the server sends them all again.
    tokens_seen: u64,
    tokens_skip: u64,
    queue: VecDeque<Result<Event>>,
    finished: bool,
    /// Connections lost or refused in a row.
    failures: u32,
}

impl Feed {
    async fn next(&mut self) -> Option<Result<Event>> {
        loop {
            if let Some(e) = self.queue.pop_front() {
                return Some(e);
            }
            if self.finished {
                return None;
            }
            if self.body.is_none() {
                match connect(self.client.clone(), self.run.clone(), self.last_id).await {
                    Ok(body) => {
                        self.body = Some(body);
                        self.parser = SseParser::default();
                        self.tokens_skip = self.tokens_seen;
                    }
                    Err(e) => {
                        if self.options.reconnect
                            && e.is_transient()
                            && self.failures < self.options.max_reconnects
                        {
                            self.failures += 1;
                            tokio::time::sleep(self.client.inner.retry.backoff(self.failures - 1))
                                .await;
                            continue;
                        }
                        self.finished = true;
                        return Some(Err(e));
                    }
                }
            }
            let Some(body) = self.body.as_mut() else {
                continue;
            };
            match tokio::time::timeout(self.options.idle_timeout, body.next()).await {
                Ok(Some(Ok(bytes))) => {
                    self.failures = 0;
                    for m in self.parser.feed(&bytes) {
                        self.take(to_event(&m));
                    }
                    if self.finished {
                        self.body = None;
                    }
                }
                lost => {
                    self.body = None;
                    let why = match lost {
                        Ok(Some(Err(e))) => format!("connection lost: {e}"),
                        Ok(None) => "the server closed the feed before the run ended".to_string(),
                        _ => format!("nothing heard for {:?}", self.options.idle_timeout),
                    };
                    if !self.options.reconnect || self.failures >= self.options.max_reconnects {
                        self.finished = true;
                        return Some(Err(Error::Stream(format!("run {}: {why}", self.run))));
                    }
                    self.failures += 1;
                    tokio::time::sleep(self.client.inner.retry.backoff(self.failures - 1)).await;
                }
            }
        }
    }

    /// An event read: given, unless it was given before the connection was
    /// lost.
    fn take(&mut self, e: Result<Event>) {
        match e {
            Ok(Event::Journal(j)) => {
                if j.id != 0 && j.id <= self.last_id {
                    return;
                }
                self.last_id = self.last_id.max(j.id);
                if j.is_terminal() {
                    self.finished = true;
                }
                self.queue.push_back(Ok(Event::Journal(j)));
            }
            Ok(Event::Token(t)) => {
                if self.tokens_skip > 0 {
                    self.tokens_skip -= 1;
                    return;
                }
                self.tokens_seen += 1;
                self.queue.push_back(Ok(Event::Token(t)));
            }
            Err(e) => self.queue.push_back(Err(e)),
        }
    }
}

type Body = Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>;

/// Opens a run's feed. Owns what it uses: the feed is held across it.
async fn connect(c: Client, run: String, last_id: u64) -> Result<Body> {
    let path = format!("/runs/{}/events", seg(&run));
    let mut rb = c
        .request(Method::GET, &path, c.tenant.as_deref())
        .header(ACCEPT, "text/event-stream");
    if let Some(r) = &c.role {
        rb = rb.query(&[("as", r)]);
    }
    // Said for a server that takes the feed up from there; one that does
    // not sends it all again, and what was given is skipped.
    if last_id > 0 {
        rb = rb.header("last-event-id", last_id.to_string());
    }
    let r = rb.send().await?;
    let status = r.status().as_u16();
    if !(200..300).contains(&status) {
        let body = r.bytes().await.unwrap_or_default();
        return Err(api_error(status, &body));
    }
    Ok(Box::pin(r.bytes_stream()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_segment_is_escaped() {
        assert_eq!(seg("r1a2-b_c"), "r1a2-b_c");
        assert_eq!(seg("../x y"), "..%2Fx%20y");
    }

    #[test]
    fn an_error_says_what_the_server_said() {
        let e = api_error(403, br#"{"error":"role `viewer` may not run `reply`"}"#);
        assert!(e.is_forbidden());
        assert_eq!(
            e.server_message(),
            Some("role `viewer` may not run `reply`")
        );
        let e = api_error(502, b"bad gateway");
        assert_eq!(e.server_message(), Some("bad gateway"));
        assert!(e.is_transient());
    }

    #[test]
    fn backoff_grows_and_stops_at_its_most() {
        let p = RetryPolicy::default();
        assert!(p.backoff(0) >= Duration::from_millis(200));
        assert!(p.backoff(1) >= Duration::from_millis(400));
        assert!(p.backoff(30) <= Duration::from_secs(5) * 5 / 4);
    }

    #[test]
    fn a_base_url_must_be_http() {
        assert!(Client::new("ftp://x").is_err());
        assert!(Client::new("not a url").is_err());
        assert_eq!(
            Client::new("http://h:7700/").unwrap().base_url(),
            "http://h:7700"
        );
    }
}
