mod agent;
pub mod archive;
mod codegraph;
mod desktop;
mod invocation;
mod native;
use crate::{
    McpTransport,
    plugins::safe_identifier,
    skills::{open_root, root_identity},
};
pub use agent::Agent;
use cap_std::fs::Dir;
use codegraph::Checkout;
pub(crate) use desktop::Desktop;
pub use desktop::{Action, Management, Operation, View};
use invocation::Routing;
pub use invocation::{Invocation, Progress};
pub use native::{Outcome, Provider, RunView, relay_if_requested};
use rmcp::{
    ClientLifecycleMode, ClientServiceExt, RoleClient, ServiceError,
    model::{CallToolRequestParams, ProtocolVersion},
    service::RunningService,
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const DEADLINE: Duration = Duration::from_secs(10);
type Client = RunningService<RoleClient, Routing>;

#[derive(Clone, Deserialize, Serialize, Debug)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProcessMode {
    Isolated,
    Shared { directory: Option<PathBuf> },
}

// The immutable revision binds the executable, arguments, scope and child environment.
struct ProcessKey {
    revision: String,
    directory: PathBuf,
    boundary: PathBuf,
    cwd_handle: Dir,
    boundary_handle: Dir,
}
impl ProcessKey {
    fn matches(&self, other: &Self) -> bool {
        fn same(a: &Dir, b: &Dir) -> bool {
            matches!((root_identity(a),root_identity(b)),(Ok(x),Ok(y)) if x==y)
        }
        self.revision == other.revision
            && self.directory == other.directory
            && self.boundary == other.boundary
            && same(&self.cwd_handle, &other.cwd_handle)
            && same(&self.boundary_handle, &other.boundary_handle)
    }
}
struct Upstream {
    client: Client,
    tools: BTreeMap<String, rmcp::model::Tool>,
    checkout_selection: Option<codegraph::Selection>,
    key: Option<ProcessKey>,
    protocol: String,
}
impl Upstream {
    fn matches(&self, wanted: Option<&ProcessKey>) -> bool {
        self.key
            .as_ref()
            .zip(wanted)
            .is_some_and(|(key, wanted)| key.matches(wanted))
    }
    fn closed(&self) -> bool {
        self.client.is_closed() || self.client.service().invalidated.is_cancelled()
    }
}

#[derive(Clone, Hash, Eq, PartialEq)]
pub struct Session {
    pub project: Option<PathBuf>,
    pub workspace: PathBuf,
    pub agent: String,
    pub session: String,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Global,
    Project,
    Workspace,
    Session,
}
#[derive(Clone, Hash, Eq, PartialEq)]
enum Owner {
    Global,
    Project(PathBuf),
    Workspace(PathBuf),
    Session(Session),
}
impl Session {
    fn owner(&self, scope: Scope) -> Option<Owner> {
        Some(match scope {
            Scope::Global => Owner::Global,
            Scope::Project => Owner::Project(self.project.clone()?),
            Scope::Workspace => Owner::Workspace(self.workspace.clone()),
            Scope::Session => Owner::Session(self.clone()),
        })
    }
}
#[derive(Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case", deny_unknown_fields)]
pub enum Definition {
    Disabled,
    Http {
        url: String,
        bearer: Option<String>,
    },
    Stdio {
        program: PathBuf,
        args: Vec<String>,
        process: ProcessMode,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    MissingKey,
    SkillPolicy,
    Invalid,
    Stale,
    Denied,
    Unavailable,
    Timeout,
    Limit,
    ArchiveUnavailable,
    ArchiveBusy,
}
#[derive(Clone, Debug, Serialize)]
pub struct Listing {
    pub name: String,
    pub scope: Scope,
    pub revision: String,
    pub transport: Option<McpTransport>,
    pub authenticated: bool,
    pub shared_process: bool,
    pub fixed_directory: bool,
    pub connection: Option<Connection>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Connection {
    pub id: String,
    pub tools: BTreeSet<String>,
    pub allowed: BTreeSet<String>,
    pub closed: bool,
    pub protocol: String,
    pub consumers: usize,
}
struct Server {
    #[cfg(windows)]
    system_root: Option<std::ffi::OsString>,
    revision: String,
    scope: Scope,
    endpoint: Definition,
    pool: Option<reqwest::Client>,
}
struct Lease {
    session: Session,
    name: String,
    revision: String,
    upstream: Arc<Upstream>,
    checkout: Option<Arc<Checkout>>,
    grants: BTreeMap<String, CancellationToken>,
}

#[derive(Default)]
pub struct Broker {
    servers: HashMap<String, HashMap<Owner, Server>>,
    leases: HashMap<String, Lease>,
}
impl Server {
    fn new(scope: Scope, endpoint: Definition) -> Result<Self, Problem> {
        let pool = match &endpoint {
            Definition::Disabled => None,
            Definition::Stdio {
                program,
                args,
                process,
            } => {
                if matches!(process, ProcessMode::Shared{directory:Some(path)} if !path.is_absolute())
                    || !program.is_absolute()
                    || args.len() > 64
                    || args.iter().any(|s| s.len() > 4096)
                {
                    return Err(Problem::Invalid);
                }
                None
            }
            Definition::Http { url, bearer } => {
                let uri = reqwest::Url::parse(url).map_err(|_| Problem::Invalid)?;
                let local = uri
                    .host_str()
                    .is_some_and(|h| matches!(h, "127.0.0.1" | "[::1]"));
                if !(uri.scheme() == "https" || uri.scheme() == "http" && local)
                    || !uri.username().is_empty()
                    || uri.password().is_some()
                    || uri.fragment().is_some()
                    || uri.query().is_some()
                    || bearer.as_ref().is_some_and(|t| {
                        t.is_empty() || t.len() > 8192 || !t.bytes().all(|c| c.is_ascii_graphic())
                    })
                {
                    return Err(Problem::Invalid);
                }
                Some(
                    reqwest::Client::builder()
                        .no_proxy()
                        .redirect(reqwest::redirect::Policy::none())
                        .connect_timeout(DEADLINE)
                        .build()
                        .map_err(|_| Problem::Unavailable)?,
                )
            }
        };
        Ok(Self {
            #[cfg(windows)]
            system_root: std::env::var_os("SystemRoot"),
            revision: Uuid::new_v4().to_string(),
            scope,
            endpoint,
            pool,
        })
    }
    fn process_key(&self, s: &Session) -> Result<Option<ProcessKey>, Problem> {
        let Definition::Stdio {
            process: ProcessMode::Shared { directory },
            ..
        } = &self.endpoint
        else {
            return Ok(None);
        };
        let directory = directory
            .as_ref()
            .unwrap_or(&s.workspace)
            .canonicalize()
            .map_err(|_| Problem::Invalid)?;
        let boundary = s
            .project
            .as_ref()
            .unwrap_or(&s.workspace)
            .canonicalize()
            .map_err(|_| Problem::Invalid)?;
        let pin = |path: &std::path::Path| {
            let dir = open_root(path).map_err(|_| Problem::Invalid)?;
            root_identity(&dir).map_err(|_| Problem::Invalid)?;
            Ok::<_, Problem>(dir)
        };
        Ok(Some(ProcessKey {
            revision: self.revision.clone(),
            cwd_handle: pin(&directory)?,
            boundary_handle: pin(&boundary)?,
            directory,
            boundary,
        }))
    }
    async fn open(&self, s: &Session, key: Option<&ProcessKey>) -> Result<Client, Problem> {
        let lifecycle = ClientLifecycleMode::Auto {
            preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            legacy_version: Some(ProtocolVersion::V_2025_11_25),
        };
        let routing = Routing::default();
        match &self.endpoint {
            Definition::Disabled => Err(Problem::Denied),
            Definition::Http { url, bearer } => {
                let mut config = StreamableHttpClientTransportConfig::with_uri(url.clone())
                    .max_json_response_size(1024 * 1024)
                    .max_sse_event_size(1024 * 1024)
                    .reinit_on_expired_session(false);
                if let Some(token) = bearer {
                    config = config.auth_header(token)
                }
                let transport = StreamableHttpClientTransport::with_client(
                    self.pool.clone().ok_or(Problem::Unavailable)?,
                    config,
                );
                routing
                    .serve_with_lifecycle(transport, lifecycle)
                    .await
                    .map_err(|_| Problem::Unavailable)
            }
            Definition::Stdio { program, args, .. } => {
                let mut command = Command::new(program);
                command
                    .env_clear()
                    .current_dir(key.map_or(&s.workspace, |k| &k.directory))
                    .args(args)
                    .kill_on_drop(true);
                // Winsock initialization requires SystemRoot even for a local Node server.
                #[cfg(windows)]
                command.env(
                    "SystemRoot",
                    self.system_root.as_ref().ok_or(Problem::Unavailable)?,
                );
                let (transport, _) = TokioChildProcess::builder(command)
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|_| Problem::Unavailable)?;
                routing
                    .serve_with_lifecycle(transport, lifecycle)
                    .await
                    .map_err(|_| Problem::Unavailable)
            }
        }
    }
    async fn discover(
        &self,
        s: &Session,
        key: Option<ProcessKey>,
    ) -> Result<Arc<Upstream>, Problem> {
        let mut retry = key.as_ref();
        loop {
            let client = self.open(s, key.as_ref()).await?;
            let info = client.peer_info().ok_or(Problem::Unavailable)?;
            if info.capabilities.tools.is_none() {
                return Err(Problem::Unavailable);
            }
            let page = match client.list_tools(None).await {
                Ok(page) => page,
                Err(ServiceError::TransportClosed) => {
                    let original = retry.take().ok_or(Problem::Unavailable)?;
                    let current = self.process_key(s)?.ok_or(Problem::Stale)?;
                    if !original.matches(&current) {
                        return Err(Problem::Stale);
                    }
                    continue;
                }
                Err(_) => return Err(Problem::Unavailable),
            };
            let protocol = info.protocol_version.to_string();
            if page.next_cursor.is_some() || page.tools.len() > 256 {
                return Err(Problem::Limit);
            }
            let mut tools = BTreeMap::new();
            let mut inventory = page.tools;
            let checkout_selection =
                codegraph::prepare(&self.endpoint, info.server_info.as_ref(), &mut inventory)?;
            for tool in inventory {
                if !safe_identifier(&tool.name)
                    || tools.insert(tool.name.to_string(), tool).is_some()
                {
                    return Err(Problem::Invalid);
                }
            }
            return Ok(Arc::new(Upstream {
                client,
                checkout_selection,
                tools,
                key,
                protocol,
            }));
        }
    }
}
impl Broker {
    fn effective(&self, s: &Session, name: &str) -> Option<&Server> {
        let layers = self.servers.get(name)?;
        [
            Scope::Session,
            Scope::Workspace,
            Scope::Project,
            Scope::Global,
        ]
        .into_iter()
        .find_map(|scope| layers.get(&s.owner(scope)?))
    }
    pub fn list(&self, s: &Session) -> Vec<Listing> {
        let mut rows: Vec<_> = self
            .servers
            .keys()
            .filter_map(|name| {
                let server = self.effective(s, name)?;
                let connection = self
                    .leases
                    .iter()
                    .find(|(_, l)| l.session == *s && l.name == *name)
                    .map(|(id, l)| Connection {
                        id: id.clone(),
                        tools: l.upstream.tools.keys().cloned().collect(),
                        allowed: l.grants.keys().cloned().collect(),
                        closed: l.upstream.closed(),
                        protocol: l.upstream.protocol.clone(),
                        consumers: self
                            .leases
                            .values()
                            .filter(|other| Arc::ptr_eq(&other.upstream, &l.upstream))
                            .count(),
                    });
                let transport = match server.endpoint {
                    Definition::Disabled => None,
                    Definition::Http { .. } => Some(McpTransport::Http),
                    Definition::Stdio { .. } => Some(McpTransport::Stdio),
                };
                Some(Listing {
                    name: name.clone(),
                    scope: server.scope,
                    revision: server.revision.clone(),
                    transport,
                    authenticated: matches!(
                        server.endpoint,
                        Definition::Http {
                            bearer: Some(_),
                            ..
                        }
                    ),
                    shared_process: matches!(
                        server.endpoint,
                        Definition::Stdio {
                            process: ProcessMode::Shared { .. },
                            ..
                        }
                    ),
                    fixed_directory: matches!(
                        server.endpoint,
                        Definition::Stdio {
                            process: ProcessMode::Shared { directory: Some(_) },
                            ..
                        }
                    ),
                    connection,
                })
            })
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        rows
    }
    pub async fn configure(
        &mut self,
        s: &Session,
        scope: Scope,
        name: &str,
        definition: Option<Definition>,
    ) -> Result<(), Problem> {
        let owner = s.owner(scope).ok_or(Problem::Invalid)?;
        if !safe_identifier(name) {
            return Err(Problem::Invalid);
        }
        if let Some(def) = definition {
            let server = Server::new(scope, def)?;
            self.servers
                .entry(name.to_owned())
                .or_default()
                .insert(owner, server);
        } else if let Some(layers) = self.servers.get_mut(name) {
            layers.remove(&owner);
            if layers.is_empty() {
                self.servers.remove(name);
            }
        }
        let stale = self
            .leases
            .iter()
            .filter(|(_, l)| {
                l.name == name
                    && self
                        .effective(&l.session, name)
                        .is_none_or(|server| server.revision != l.revision)
            })
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in stale {
            self.release(&id).await;
        }
        Ok(())
    }
    pub async fn connect(
        &mut self,
        s: &Session,
        name: &str,
        revision: &str,
    ) -> Result<String, Problem> {
        let server = self
            .effective(s, name)
            .filter(|server| server.revision == revision)
            .ok_or(Problem::Stale)?;
        let key = server.process_key(s)?;
        let mut retired = Vec::new();
        let mut shared = None;
        for (id, lease) in &self.leases {
            if lease.revision != revision {
                continue;
            }
            let own = lease.session == *s;
            if !own && !lease.upstream.matches(key.as_ref()) {
                continue;
            }
            if lease.upstream.closed() {
                retired.push(id.clone());
            } else if own {
                return Err(Problem::Stale);
            } else {
                shared = Some(Arc::clone(&lease.upstream));
            }
        }
        for id in retired {
            self.release(&id).await;
        }
        if self.leases.len() >= 64 {
            return Err(Problem::Limit);
        }
        let upstream = if let Some(shared) = shared {
            shared
        } else {
            let server = self.effective(s, name).ok_or(Problem::Stale)?;
            timeout(DEADLINE * 2, server.discover(s, key))
                .await
                .map_err(|_| Problem::Timeout)??
        };
        let checkout = upstream
            .checkout_selection
            .map(|selection| Checkout::bind(&s.workspace, selection).map(Arc::new))
            .transpose()?;
        let id = Uuid::new_v4().to_string();
        self.leases.insert(
            id.clone(),
            Lease {
                session: s.clone(),
                name: name.into(),
                revision: revision.into(),
                upstream,
                checkout,
                grants: BTreeMap::new(),
            },
        );
        Ok(id)
    }
    fn lease(&mut self, s: &Session, id: &str) -> Result<&mut Lease, Problem> {
        self.leases
            .get_mut(id)
            .filter(|l| l.session == *s)
            .ok_or(Problem::Denied)
    }
    pub fn grant(&mut self, s: &Session, id: &str, tools: BTreeSet<String>) -> Result<(), Problem> {
        let lease = self.lease(s, id)?;
        if !tools.iter().all(|t| lease.upstream.tools.contains_key(t)) || lease.upstream.closed() {
            return Err(Problem::Denied);
        }
        lease.grants.retain(|tool, grant| {
            if tools.contains(tool) {
                true
            } else {
                grant.cancel();
                false
            }
        });
        for name in tools {
            lease.grants.entry(name).or_default();
        }
        Ok(())
    }
    pub fn call(
        &self,
        s: &Session,
        id: &str,
        tool: &str,
        args: serde_json::Map<String, serde_json::Value>,
    ) -> Result<Invocation, Problem> {
        let lease = self.authorized(s, id)?;
        let grant = lease.grants.get(tool).ok_or(Problem::Denied)?;
        lease
            .upstream
            .invoke(lease.checkout.as_deref(), grant, tool, args)
    }
    fn authorized(&self, s: &Session, id: &str) -> Result<&Lease, Problem> {
        let lease = self
            .leases
            .get(id)
            .filter(|l| l.session == *s)
            .ok_or(Problem::Denied)?;
        if lease.upstream.closed() {
            return Err(Problem::Stale);
        }
        Ok(lease)
    }
    async fn release(&mut self, id: &str) {
        let Some(lease) = self.leases.remove(id) else {
            return;
        };
        for grant in lease.grants.values() {
            grant.cancel();
        }
        if let Some(mut upstream) = Arc::into_inner(lease.upstream) {
            let _ = upstream
                .client
                .close_with_timeout(Duration::from_secs(3))
                .await;
        }
    }
    pub async fn disconnect(&mut self, s: &Session, id: &str) -> Result<(), Problem> {
        self.lease(s, id)?;
        self.release(id).await;
        Ok(())
    }
    pub async fn end(&mut self, s: &Session) {
        for layers in self.servers.values_mut() {
            layers.remove(&Owner::Session(s.clone()));
        }
        self.servers.retain(|_, layers| !layers.is_empty());
        let ids: Vec<_> = self
            .leases
            .iter()
            .filter(|(_, l)| l.session == *s)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.release(&id).await;
        }
    }
}
