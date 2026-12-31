use crate::{McpTransport, plugins::safe_identifier};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, CallToolResult},
    service::RunningService,
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};
use uuid::Uuid;

const DEADLINE: Duration = Duration::from_secs(10);
type Client = RunningService<RoleClient, ()>;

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
    Http { url: String, bearer: Option<String> },
    Stdio { program: PathBuf, args: Vec<String> },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    Invalid,
    Stale,
    Denied,
    Unavailable,
    Timeout,
    Limit,
}
#[derive(Serialize)]
pub struct Listing {
    pub name: String,
    pub scope: Scope,
    pub revision: String,
    pub transport: Option<McpTransport>,
    pub authenticated: bool,
    pub connection: Option<Connection>,
}
#[derive(Serialize)]
pub struct Connection {
    pub id: String,
    pub tools: BTreeSet<String>,
    pub allowed: BTreeSet<String>,
    pub closed: bool,
}
struct Server {
    revision: String,
    scope: Scope,
    endpoint: Definition,
    pool: Option<reqwest::Client>,
}
struct Lease {
    session: Session,
    name: String,
    revision: String,
    client: Client,
    tools: BTreeSet<String>,
    allowed: BTreeSet<String>,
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
            Definition::Stdio { program, args } => {
                if !program.is_absolute() || args.len() > 64 || args.iter().any(|s| s.len() > 4096)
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
            revision: Uuid::new_v4().to_string(),
            scope,
            endpoint,
            pool,
        })
    }
    async fn open(&self, s: &Session) -> Result<Client, Problem> {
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
                ().serve(transport).await.map_err(|_| Problem::Unavailable)
            }
            Definition::Stdio { program, args } => {
                let mut command = Command::new(program);
                command
                    .env_clear()
                    .current_dir(&s.workspace)
                    .args(args)
                    .kill_on_drop(true);
                let (transport, _) = TokioChildProcess::builder(command)
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|_| Problem::Unavailable)?;
                ().serve(transport).await.map_err(|_| Problem::Unavailable)
            }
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
                        tools: l.tools.clone(),
                        allowed: l.allowed.clone(),
                        closed: l.client.is_closed(),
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
        if self
            .leases
            .values()
            .any(|l| l.session == *s && l.name == name)
        {
            return Err(Problem::Stale);
        }
        if self.leases.len() >= 64 {
            return Err(Problem::Limit);
        }
        let (client, tools) = timeout(DEADLINE, async {
            let client = server.open(s).await?;
            let page = client
                .list_tools(None)
                .await
                .map_err(|_| Problem::Unavailable)?;
            if page.next_cursor.is_some() || page.tools.len() > 256 {
                return Err(Problem::Limit);
            }
            let mut names = BTreeSet::new();
            for tool in page.tools {
                if !safe_identifier(&tool.name) || !names.insert(tool.name.to_string()) {
                    return Err(Problem::Invalid);
                }
            }
            Ok((client, names))
        })
        .await
        .map_err(|_| Problem::Timeout)??;
        let id = Uuid::new_v4().to_string();
        self.leases.insert(
            id.clone(),
            Lease {
                session: s.clone(),
                name: name.into(),
                revision: revision.into(),
                client,
                tools,
                allowed: BTreeSet::new(),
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
        if !tools.is_subset(&lease.tools) || lease.client.is_closed() {
            return Err(Problem::Denied);
        }
        lease.allowed = tools;
        Ok(())
    }
    pub async fn call(
        &mut self,
        s: &Session,
        id: &str,
        tool: &str,
        args: serde_json::Map<String, serde_json::Value>,
    ) -> Result<CallToolResult, Problem> {
        let lease = self.lease(s, id)?;
        if !lease.allowed.contains(tool) {
            return Err(Problem::Denied);
        }
        let result = timeout(
            DEADLINE,
            lease
                .client
                .call_tool(CallToolRequestParams::new(tool.to_owned()).with_arguments(args)),
        )
        .await;
        match result {
            Ok(Ok(value)) => Ok(value),
            other => {
                self.release(id).await;
                Err(if other.is_err() {
                    Problem::Timeout
                } else {
                    Problem::Unavailable
                })
            }
        }
    }
    async fn release(&mut self, id: &str) {
        if let Some(mut l) = self.leases.remove(id) {
            let _ = l.client.close_with_timeout(Duration::from_secs(3)).await;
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
