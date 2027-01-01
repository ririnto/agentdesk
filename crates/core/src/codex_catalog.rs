use crate::plugins::{AuthPolicy, InstallPolicy, SourceKind, safe_identifier, safe_version};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashSet},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tungstenite::{
    Error as WsError, HandshakeError, Message, WebSocket, client::client_with_config,
    protocol::WebSocketConfig,
};

const REQUEST_BUDGET: Duration = Duration::from_secs(8);
const CONNECT_BUDGET: Duration = Duration::from_secs(2);
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
const MAX_MESSAGES: usize = 32;
const MAX_ENTRIES: usize = 512;
const MAX_MARKETPLACES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CodexCatalogStage {
    Connection,
    Initialize,
    Catalog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CodexCatalogProblem {
    ConsentRequired,
    InvalidPort,
    ConnectionUnavailable,
    AuthenticationRequired,
    TimedOut,
    InvalidProtocol,
    ConflictingEvidence,
    UnsupportedMethod,
    Rejected { code: i64 },
    InteractiveRequest,
    TooLarge,
    Duplicate,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginCatalogScope {
    Local,
    CuratedRemote,
    DefaultRemote,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all(deserialize = "SCREAMING_SNAKE_CASE", serialize = "snake_case"))]
pub enum PluginAvailability {
    Available,
    DisabledByAdmin,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginDisabledReason {
    DisabledByAdmin,
    PlanNotEligible,
    RequiredAppUnavailable,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginCatalogObservation {
    pub scope: PluginCatalogScope,
    pub evidence: CodexCatalogEvidence,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all(deserialize = "SCREAMING_SNAKE_CASE", serialize = "snake_case"))]
pub enum PluginInstallPolicySource {
    WorkspaceSetting,
    ImplicitCanonicalApp,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, PartialEq, Eq)]
enum ListingOrigin {
    Local(String),
    Remote(String),
}

impl std::fmt::Debug for ListingOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[private source]")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodexCatalogEntry {
    #[serde(skip)]
    origin: ListingOrigin,
    #[serde(skip)]
    summary_identity: [u8; 32],
    pub id: String,
    pub name: String,
    pub marketplace: String,
    pub availability: Option<PluginAvailability>,
    pub disabled_reason: Option<PluginDisabledReason>,
    pub advertised_version: Option<String>,
    pub local_version: Option<String>,
    pub installed: bool,
    pub installed_at: Option<i64>,
    pub enabled: bool,
    pub source: SourceKind,
    pub install_policy: InstallPolicy,
    pub install_policy_source: Option<PluginInstallPolicySource>,
    pub must_show_installation_interstitial: Option<bool>,
    pub auth_policy: AuthPolicy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CodexCatalogEvidence<T = CodexCatalogEntry> {
    Ready {
        port: u16,
        observed_at: Option<u64>,
        entries: Vec<T>,
        partial: bool,
    },
    Unavailable {
        stage: CodexCatalogStage,
        problem: CodexCatalogProblem,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpReadRequest {
    pub port: u16,
    pub consent: bool,
    pub thread_id: String,
    pub server_name: String,
    pub environment_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodexMcpEntry {
    pub thread_id: String,
    pub server_name: String,
    pub environment_id: Option<String>,
    pub result: McpInspection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase", serialize = "snake_case"))]
pub enum McpConnection {
    NotStarted,
    Starting,
    Connected,
    AuthenticationRequired,
    Failed,
    Cancelled,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase", serialize = "snake_case"))]
pub enum McpAuthentication {
    Unknown,
    Unsupported,
    NotLoggedIn,
    BearerToken,
    #[serde(rename(deserialize = "oAuth"))]
    OAuth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransport {
    Http,
    Stdio,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum McpInspection {
    Missing,
    Observed {
        connection: Option<McpConnection>,
        authentication: McpAuthentication,
        transport: McpTransport,
        capabilities_reported: bool,
        tools: Option<usize>,
        resources: usize,
        resource_templates: usize,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpResponse {
    data: Vec<McpServer>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpServer {
    name: String,
    environment_id: Option<String>,
    runtime_status: Option<McpConnection>,
    auth_status: McpAuthentication,
    #[serde(default, deserialize_with = "present_value")]
    http_origin: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    tools_error: Option<Value>,
    server_capabilities: Option<serde_json::Map<String, Value>>,
    tools: serde_json::Map<String, Value>,
    resources: Vec<Value>,
    resource_templates: Vec<Value>,
}

const SUBAGENT_LIMIT: usize = 32;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentReadRequest {
    pub port: u16,
    pub consent: bool,
    pub parent_thread_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase", serialize = "snake_case"))]
pub enum SubagentActiveFlag {
    WaitingOnApproval,
    WaitingOnUserInput,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all(deserialize = "camelCase", serialize = "snake_case")
)]
pub enum SubagentStatus {
    NotLoaded,
    Idle,
    SystemError,
    Active {
        #[serde(rename(deserialize = "activeFlags", serialize = "active_flags"))]
        active_flags: Vec<SubagentActiveFlag>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase", serialize = "snake_case"))]
pub struct CodexSubagentEntry {
    pub id: String,
    pub parent_thread_id: String,
    pub session_id: String,
    pub agent_nickname: Option<String>,
    pub agent_role: Option<String>,
    pub model_provider: String,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub ephemeral: bool,
    pub status: SubagentStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodexSubagentObservation {
    pub parent_thread_id: Option<String>,
    pub evidence: CodexCatalogEvidence<CodexSubagentEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceConfigReadRequest {
    pub port: u16,
    pub consent: bool,
    pub root: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodexWorkspaceConfiguration<T> {
    pub workspace_root: String,
    pub port: u16,
    pub evidence: CodexCatalogEvidence<T>,
}

pub type CodexWorkspaceCapacity = CodexWorkspaceConfiguration<u64>;
pub type CodexWorkspaceMcpConfig = CodexWorkspaceConfiguration<McpConfiguredEntry>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct McpConfiguredEntry {
    pub name: String,
    pub enabled: Option<bool>,
    pub transport: McpTransport,
    pub environment_id: Option<String>,
}

fn decode_workspace_capacity(value: Value) -> CatalogEntries<u64> {
    let config = value
        .get("config")
        .and_then(Value::as_object)
        .ok_or(CodexCatalogProblem::InvalidProtocol)?;
    let origins = value
        .get("origins")
        .and_then(Value::as_object)
        .ok_or(CodexCatalogProblem::InvalidProtocol)?;
    let limit = origins
        .get("agents.max_concurrent_threads_per_session")
        .filter(|origin| origin.is_object())
        .and_then(|_| config.get("agents"))
        .and_then(|agents| agents.get("max_concurrent_threads_per_session"))
        .and_then(Value::as_u64)
        .filter(|limit| (1..=9_007_199_254_740_991).contains(limit));
    Ok((limit.into_iter().collect(), false))
}

fn decode_mcp_configuration(value: Value) -> CatalogEntries<McpConfiguredEntry> {
    let config = value
        .get("config")
        .and_then(Value::as_object)
        .ok_or(CodexCatalogProblem::InvalidProtocol)?;
    let servers = match config.get("mcp_servers") {
        None | Some(Value::Null) => return Ok((Vec::new(), true)),
        Some(Value::Object(servers)) => servers,
        _ => return Err(CodexCatalogProblem::InvalidProtocol),
    };
    let mut entries = Vec::new();
    let mut partial = servers.len() > MAX_ENTRIES;
    for (name, server) in servers.iter().take(MAX_ENTRIES) {
        if !safe_identifier(name) || !server.is_object() {
            partial = true;
            continue;
        }
        let is_configured = |field| {
            server
                .get(field)
                .and_then(Value::as_str)
                .is_some_and(|value| !value.is_empty())
        };
        let transport = match (is_configured("command"), is_configured("url")) {
            (true, false) => McpTransport::Stdio,
            (false, true) => McpTransport::Http,
            _ => McpTransport::Unknown,
        };
        let environment_id = server
            .get("environment_id")
            .and_then(Value::as_str)
            .filter(|value| safe_identifier(value))
            .map(str::to_owned);
        entries.push(McpConfiguredEntry {
            name: name.to_owned(),
            enabled: server.get("enabled").and_then(Value::as_bool),
            transport,
            environment_id,
        });
    }
    Ok((entries, partial))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubagentResponse {
    data: Vec<CodexSubagentEntry>,
    next_cursor: Option<String>,
}

fn decode_subagents(value: Value, parent: &str) -> CatalogEntries<CodexSubagentEntry> {
    let response: SubagentResponse =
        serde_json::from_value(value).map_err(|_| CodexCatalogProblem::InvalidProtocol)?;
    if response.data.len() > SUBAGENT_LIMIT {
        return Err(CodexCatalogProblem::TooLarge);
    }
    let mut ids = HashSet::new();
    for child in &response.data {
        if child.parent_thread_id != parent
            || child.id == parent
            || !valid_thread_id(&child.id)
            || [
                Some(child.session_id.as_str()),
                Some(child.model_provider.as_str()),
                child.model.as_deref(),
                child.agent_nickname.as_deref(),
                child.agent_role.as_deref(),
                child.reasoning_effort.as_deref(),
            ]
            .into_iter()
            .flatten()
            .any(|value| {
                value.trim().is_empty() || value.len() > 128 || value.chars().any(char::is_control)
            })
        {
            return Err(CodexCatalogProblem::InvalidProtocol);
        }
        if !ids.insert(&child.id) {
            return Err(CodexCatalogProblem::Duplicate);
        }
    }
    Ok((response.data, response.next_cursor.is_some()))
}

fn valid_thread_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn decode_mcp(
    value: Value,
    thread_id: &str,
    server_name: &str,
    environment_id: Option<&str>,
) -> CatalogEntries<CodexMcpEntry> {
    let response: McpResponse =
        serde_json::from_value(value).map_err(|_| CodexCatalogProblem::InvalidProtocol)?;
    if response.data.len() > 1 || response.next_cursor.is_some() {
        return Err(CodexCatalogProblem::Duplicate);
    }
    let (actual_environment, result) = match response.data.into_iter().next() {
        None => (environment_id.map(str::to_owned), McpInspection::Missing),
        Some(server) => {
            if server.name != server_name
                || server
                    .environment_id
                    .as_deref()
                    .is_some_and(|id| !safe_identifier(id))
                || environment_id.is_some_and(|id| server.environment_id.as_deref() != Some(id))
            {
                return Err(CodexCatalogProblem::InvalidProtocol);
            }
            let transport = match server.http_origin {
                Some(Value::String(origin)) if !origin.is_empty() => McpTransport::Http,
                Some(Value::Null) => McpTransport::Stdio,
                None => McpTransport::Unknown,
                _ => return Err(CodexCatalogProblem::InvalidProtocol),
            };
            let tools = match server.tools_error {
                Some(Value::Null) => Some(server.tools.len()),
                Some(Value::String(_)) | None => None,
                _ => return Err(CodexCatalogProblem::InvalidProtocol),
            };
            (
                server.environment_id,
                McpInspection::Observed {
                    connection: server.runtime_status,
                    authentication: server.auth_status,
                    transport,
                    capabilities_reported: server.server_capabilities.is_some(),
                    tools,
                    resources: server.resources.len(),
                    resource_templates: server.resource_templates.len(),
                },
            )
        }
    };
    Ok((
        vec![CodexMcpEntry {
            thread_id: thread_id.to_owned(),
            server_name: server_name.to_owned(),
            environment_id: actual_environment,
            result,
        }],
        false,
    ))
}

struct DeadlineStream {
    stream: TcpStream,
    deadline: Instant,
}

impl DeadlineStream {
    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|duration| !duration.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

impl Read for DeadlineStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(buffer)
    }
}

impl Write for DeadlineStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.flush()
    }
}

fn io_problem(error: &io::Error) -> CodexCatalogProblem {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => CodexCatalogProblem::TimedOut,
        _ => CodexCatalogProblem::ConnectionUnavailable,
    }
}

fn ws_problem(error: WsError) -> CodexCatalogProblem {
    match error {
        WsError::Io(error) => io_problem(&error),
        WsError::Capacity(_) => CodexCatalogProblem::TooLarge,
        WsError::Http(response) if matches!(response.status().as_u16(), 401 | 403) => {
            CodexCatalogProblem::AuthenticationRequired
        }
        WsError::ConnectionClosed | WsError::AlreadyClosed => {
            CodexCatalogProblem::ConnectionUnavailable
        }
        _ => CodexCatalogProblem::InvalidProtocol,
    }
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default, deserialize_with = "present_value")]
    id: Option<Value>,
    method: Option<String>,
    result: Option<Value>,
    error: Option<RpcError>,
}

fn present_value<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
struct RpcError {
    code: i64,
}

fn response(
    socket: &mut WebSocket<DeadlineStream>,
    expected_id: u64,
) -> Result<Value, CodexCatalogProblem> {
    for _ in 0..MAX_MESSAGES {
        match socket.read().map_err(ws_problem)? {
            Message::Text(message) => {
                let envelope: Envelope = serde_json::from_str(&message)
                    .map_err(|_| CodexCatalogProblem::InvalidProtocol)?;
                if envelope.method.is_some() {
                    if envelope.id.is_some() {
                        return Err(CodexCatalogProblem::InteractiveRequest);
                    }
                    if envelope.result.is_some() || envelope.error.is_some() {
                        return Err(CodexCatalogProblem::InvalidProtocol);
                    }
                    continue;
                }
                if envelope.id.as_ref().and_then(Value::as_u64) != Some(expected_id) {
                    return Err(CodexCatalogProblem::InvalidProtocol);
                }
                return match (envelope.result, envelope.error) {
                    (Some(result), None) => Ok(result),
                    (None, Some(error)) if error.code == -32601 => {
                        Err(CodexCatalogProblem::UnsupportedMethod)
                    }
                    (None, Some(error)) => Err(CodexCatalogProblem::Rejected { code: error.code }),
                    _ => Err(CodexCatalogProblem::InvalidProtocol),
                };
            }
            Message::Ping(_) | Message::Pong(_) => {}
            Message::Close(_) => return Err(CodexCatalogProblem::ConnectionUnavailable),
            _ => return Err(CodexCatalogProblem::InvalidProtocol),
        }
    }
    Err(CodexCatalogProblem::TooLarge)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Initialization {
    user_agent: String,
    platform_family: String,
    platform_os: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogResponse {
    marketplaces: Vec<Marketplace>,
    #[serde(default)]
    marketplace_load_errors: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Marketplace {
    name: String,
    // Remote-only markets send an explicit null. An omitted field proves no scope.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    path: Option<String>,
    plugins: Vec<ProviderPlugin>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderPlugin {
    remote_plugin_id: Option<String>,
    share_context: Option<ShareContext>,
    eligible_plan_types: Option<BTreeSet<String>>,
    id: String,
    name: String,
    version: Option<String>,
    local_version: Option<String>,
    availability: Option<PluginAvailability>,
    disabled_reason: Option<PluginDisabledReason>,
    installed: bool,
    installed_at: Option<i64>,
    enabled: bool,
    source: ProviderSource,
    install_policy: InstallPolicy,
    install_policy_source: Option<PluginInstallPolicySource>,
    must_show_installation_interstitial: Option<bool>,
    auth_policy: AuthPolicy,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareContext {
    remote_plugin_id: String,
    remote_version: Option<String>,
    creator_account_user_id: Option<String>,
    discoverability: Option<String>,
    can_publish_to_workspace: Option<bool>,
    share_principals: Option<BTreeSet<SharePrincipal>>,
}

#[derive(Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
struct SharePrincipal {
    principal_id: String,
    principal_type: String,
    role: String,
}

impl ProviderPlugin {
    // Compare the same typed fields on all three reads without retaining private URLs.
    fn identity(&self) -> Result<[u8; 32], CodexCatalogProblem> {
        use sha2::{Digest, Sha256};
        let bytes = serde_json::to_vec(self).map_err(|_| CodexCatalogProblem::InvalidProtocol)?;
        Ok(Sha256::digest(bytes).into())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum ProviderSource {
    Local {
        path: String,
    },
    Git {
        url: String,
        path: Option<String>,
        ref_name: Option<String>,
        sha: Option<String>,
    },
    Npm {
        package: String,
        registry: Option<String>,
        version: Option<String>,
    },
    Remote,
}

impl ProviderSource {
    fn kind(self) -> Result<SourceKind, CodexCatalogProblem> {
        let valid = |value: &str| {
            !value.trim().is_empty() && value.len() <= 8192 && !value.chars().any(char::is_control)
        };
        Ok(match self {
            Self::Local { path } if valid(&path) => SourceKind::Local,
            Self::Git { url, path, .. } if valid(&url) && path.as_deref().is_none_or(valid) => {
                if path.is_some() {
                    SourceKind::GitSubdir
                } else {
                    SourceKind::Git
                }
            }
            Self::Npm { package, .. } if valid(&package) => SourceKind::Npm,
            Self::Remote => SourceKind::Remote,
            _ => return Err(CodexCatalogProblem::InvalidProtocol),
        })
    }
}

fn scoped_catalog(
    value: Value,
    scope: PluginCatalogScope,
) -> Result<CatalogResponse, CodexCatalogProblem> {
    let mut catalog: CatalogResponse =
        serde_json::from_value(value).map_err(|_| CodexCatalogProblem::InvalidProtocol)?;
    if catalog.marketplaces.len() > MAX_MARKETPLACES
        || catalog
            .marketplaces
            .iter()
            .map(|market| market.plugins.len())
            .sum::<usize>()
            > MAX_ENTRIES
    {
        return Err(CodexCatalogProblem::TooLarge);
    }
    if scope == PluginCatalogScope::DefaultRemote {
        catalog
            .marketplaces
            .retain(|market| market.name == "openai-curated-remote");
    }
    let mut names = HashSet::new();
    for market in &catalog.marketplaces {
        if !names.insert(&market.name) {
            return Err(CodexCatalogProblem::Duplicate);
        }
        let matches_scope = match (scope, &market.path) {
            (PluginCatalogScope::Local, Some(path)) => {
                std::path::Path::new(path).is_absolute()
                    && path.len() <= 8192
                    && !path.chars().any(char::is_control)
            }
            (PluginCatalogScope::CuratedRemote | PluginCatalogScope::DefaultRemote, None) => true,
            _ => false,
        };
        if !matches_scope || !safe_identifier(&market.name) {
            return Err(CodexCatalogProblem::InvalidProtocol);
        }
    }
    Ok(catalog)
}

fn decode_catalog(value: Value, scope: PluginCatalogScope) -> CatalogEntries<CodexCatalogEntry> {
    let catalog = scoped_catalog(value, scope)?;
    let partial = !catalog.marketplace_load_errors.is_empty();
    let mut entries = Vec::new();
    let mut ids = HashSet::new();
    let mut remote_ids = HashSet::new();
    for market in catalog.marketplaces {
        for plugin in market.plugins {
            if !safe_identifier(&plugin.name)
                || plugin.id != format!("{}@{}", plugin.name, market.name)
                || plugin
                    .version
                    .as_deref()
                    .is_some_and(|version| !safe_version(version))
                || plugin
                    .local_version
                    .as_deref()
                    .is_some_and(|version| !safe_version(version))
            {
                return Err(CodexCatalogProblem::InvalidProtocol);
            }
            if !ids.insert(plugin.id.clone()) {
                return Err(CodexCatalogProblem::Duplicate);
            }
            let summary_identity = plugin.identity()?;
            let origin = match &market.path {
                Some(path) => ListingOrigin::Local(path.clone()),
                None => {
                    let id = plugin
                        .remote_plugin_id
                        .filter(|id| {
                            matches!(plugin.source, ProviderSource::Remote)
                                && !id.is_empty()
                                && id.len() <= 256
                                && id
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"-_~".contains(&b))
                        })
                        .ok_or(CodexCatalogProblem::InvalidProtocol)?;
                    if !remote_ids.insert(id.clone()) {
                        return Err(CodexCatalogProblem::Duplicate);
                    }
                    ListingOrigin::Remote(id)
                }
            };
            entries.push(CodexCatalogEntry {
                origin,
                summary_identity,
                id: plugin.id,
                name: plugin.name,
                marketplace: market.name.clone(),
                availability: plugin.availability,
                disabled_reason: plugin.disabled_reason,
                advertised_version: plugin.version,
                local_version: plugin.local_version,
                installed: plugin.installed,
                installed_at: plugin.installed_at.filter(|timestamp| {
                    (-8_640_000_000_000..=8_640_000_000_000).contains(timestamp)
                }),
                enabled: plugin.enabled,
                source: plugin.source.kind()?,
                install_policy: plugin.install_policy,
                install_policy_source: plugin.install_policy_source,
                must_show_installation_interstitial: plugin.must_show_installation_interstitial,
                auth_policy: plugin.auth_policy,
            });
        }
    }
    Ok((entries, partial))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginDetailReadRequest {
    pub port: u16,
    pub consent: bool,
    pub plugin_id: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct PluginDetailSkill {
    pub name: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodexPluginDetail {
    pub plugin_id: String,
    pub skills: Vec<PluginDetailSkill>,
    pub mcp_servers: Vec<String>,
    pub hook_events: Vec<String>,
    pub local_version: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderPluginDetail {
    marketplace_name: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    marketplace_path: Option<String>,
    summary: ProviderPlugin,
    skills: Vec<PluginDetailSkill>,
    mcp_servers: Vec<String>,
    hooks: Vec<ProviderHook>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderHook {
    event_name: String,
}

fn decode_plugin_detail(
    value: Value,
    selected: &CodexCatalogEntry,
) -> CatalogEntries<CodexPluginDetail> {
    let detail: ProviderPluginDetail = serde_json::from_value(
        value
            .get("plugin")
            .cloned()
            .ok_or(CodexCatalogProblem::InvalidProtocol)?,
    )
    .map_err(|_| CodexCatalogProblem::InvalidProtocol)?;
    let same_source = match &selected.origin {
        ListingOrigin::Local(path) => detail.marketplace_path.as_ref() == Some(path),
        ListingOrigin::Remote(_) => {
            detail.marketplace_path.is_none()
                && (detail.summary.installed || detail.hooks.is_empty())
        }
    };
    if !same_source
        || detail.summary.identity()? != selected.summary_identity
        || detail.marketplace_name != selected.marketplace
    {
        return Err(CodexCatalogProblem::ConflictingEvidence);
    }
    if detail.skills.len() + detail.mcp_servers.len() + detail.hooks.len() > MAX_ENTRIES {
        return Err(CodexCatalogProblem::TooLarge);
    }
    let mut partial = false;
    let mut skills = detail.skills;
    skills.retain(|skill| {
        let valid = safe_identifier(&skill.name)
            || skill.name.split_once(':').is_some_and(|(prefix, name)| {
                prefix == detail.summary.name && safe_identifier(name)
            });
        partial |= !valid;
        valid
    });
    let mut mcp_servers = detail.mcp_servers;
    mcp_servers.retain(|name| {
        let valid = safe_identifier(name);
        partial |= !valid;
        valid
    });
    let hook_events = detail
        .hooks
        .into_iter()
        .filter_map(|hook| {
            let valid = safe_identifier(&hook.event_name);
            partial |= !valid;
            valid.then_some(hook.event_name)
        })
        .collect();
    Ok((
        vec![CodexPluginDetail {
            plugin_id: selected.id.clone(),
            skills,
            mcp_servers,
            hook_events,
            local_version: detail
                .summary
                .local_version
                .filter(|version| safe_version(version)),
        }],
        partial,
    ))
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CodexSkillScope {
    User,
    Repo,
    System,
    Admin,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct CodexSkillEntry {
    pub name: String,
    pub scope: CodexSkillScope,
    pub enabled: bool,
    pub plugin_id: Option<String>,
}

#[derive(Deserialize)]
struct SkillsResponse {
    data: Vec<SkillsGroup>,
}

#[derive(Deserialize)]
struct SkillsGroup {
    skills: Vec<CodexSkillEntry>,
    errors: Vec<serde::de::IgnoredAny>,
}

fn decode_skills(value: Value) -> Result<(Vec<CodexSkillEntry>, bool), CodexCatalogProblem> {
    let response: SkillsResponse =
        serde_json::from_value(value).map_err(|_| CodexCatalogProblem::InvalidProtocol)?;
    if response.data.len() != 1 {
        return Err(CodexCatalogProblem::InvalidProtocol);
    }
    let group = response
        .data
        .into_iter()
        .next()
        .ok_or(CodexCatalogProblem::InvalidProtocol)?;
    if group.skills.len() > MAX_ENTRIES {
        return Err(CodexCatalogProblem::TooLarge);
    }
    for skill in &group.skills {
        if !safe_identifier(&skill.name)
            || skill.plugin_id.as_deref().is_some_and(|id| {
                !id.split_once('@').is_some_and(|(name, marketplace)| {
                    safe_identifier(name) && safe_identifier(marketplace)
                })
            })
        {
            return Err(CodexCatalogProblem::InvalidProtocol);
        }
    }
    Ok((group.skills, !group.errors.is_empty()))
}

type CatalogEntries<T> = Result<(Vec<T>, bool), CodexCatalogProblem>;
type CatalogRead<T> = Result<(Vec<T>, bool), (CodexCatalogStage, CodexCatalogProblem)>;

fn read_provider<T>(
    port: u16,
    budget: Duration,
    method: &str,
    params: Value,
    experimental: bool,
    decode: impl FnOnce(Value) -> CatalogEntries<T>,
) -> CatalogRead<T> {
    let deadline = Instant::now() + budget;
    let stream = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        CONNECT_BUDGET.min(budget),
    )
    .map_err(|error| (CodexCatalogStage::Connection, io_problem(&error)))?;
    let config = WebSocketConfig::default()
        .read_buffer_size(16 * 1024)
        .write_buffer_size(16 * 1024)
        .max_write_buffer_size(64 * 1024)
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let (mut socket, _) = client_with_config(
        format!("ws://127.0.0.1:{port}/"),
        DeadlineStream { stream, deadline },
        Some(config),
    )
    .map_err(|error| {
        let problem = match error {
            HandshakeError::Failure(error) => ws_problem(error),
            HandshakeError::Interrupted(_) => CodexCatalogProblem::TimedOut,
        };
        (CodexCatalogStage::Connection, problem)
    })?;
    let result = (|| {
        socket.send(Message::Text(json!({
            "id": 1,
            "method": "initialize",
            "params": {
                "clientInfo": { "name": "agentdesk", "title": "AgentDesk", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "experimentalApi": experimental }
            }
        }).to_string().into())).map_err(|error| (CodexCatalogStage::Initialize, ws_problem(error)))?;
        let initialized: Initialization = serde_json::from_value(
            response(&mut socket, 1).map_err(|problem| (CodexCatalogStage::Initialize, problem))?,
        )
        .map_err(|_| {
            (
                CodexCatalogStage::Initialize,
                CodexCatalogProblem::InvalidProtocol,
            )
        })?;
        if initialized.user_agent.trim().is_empty()
            || initialized.platform_family.trim().is_empty()
            || initialized.platform_os.trim().is_empty()
        {
            return Err((
                CodexCatalogStage::Initialize,
                CodexCatalogProblem::InvalidProtocol,
            ));
        }
        socket
            .send(Message::Text(
                json!({"method": "initialized"}).to_string().into(),
            ))
            .map_err(|error| (CodexCatalogStage::Initialize, ws_problem(error)))?;
        socket
            .send(Message::Text(
                json!({
                    "id": 2,
                    "method": method,
                    "params": params
                })
                .to_string()
                .into(),
            ))
            .map_err(|error| (CodexCatalogStage::Catalog, ws_problem(error)))?;
        let value =
            response(&mut socket, 2).map_err(|problem| (CodexCatalogStage::Catalog, problem))?;
        decode(value).map_err(|problem| (CodexCatalogStage::Catalog, problem))
    })();
    let _ = socket.close(None);
    result
}

fn read_catalog(
    port: u16,
    budget: Duration,
    scope: PluginCatalogScope,
) -> CatalogRead<CodexCatalogEntry> {
    let params = match scope {
        PluginCatalogScope::Local => {
            json!({"cwds":[],"marketplaceKinds":["local"],"forceRefetch":false})
        }
        PluginCatalogScope::CuratedRemote => {
            json!({"cwds":[],"marketplaceKinds":["vertical"],"forceRefetch":true})
        }
        PluginCatalogScope::DefaultRemote => json!({"cwds":[],"forceRefetch":true}),
    };
    read_provider(port, budget, "plugin/list", params, false, |value| {
        decode_catalog(value, scope)
    })
}

pub(crate) fn observe(port: u16, consent: bool, scope: PluginCatalogScope) -> CodexCatalogEvidence {
    observe_read(port, consent, |port, budget| {
        read_catalog(port, budget, scope)
    })
}

pub(crate) fn observe_plugin_detail(
    input: &PluginDetailReadRequest,
    catalog: Option<&PluginCatalogObservation>,
) -> CodexCatalogEvidence<CodexPluginDetail> {
    observe_read(input.port, input.consent, |port, budget| {
        let invalid = (
            CodexCatalogStage::Catalog,
            CodexCatalogProblem::InvalidProtocol,
        );
        let Some(PluginCatalogObservation {
            scope,
            evidence:
                CodexCatalogEvidence::Ready {
                    port: observed,
                    entries,
                    ..
                },
        }) = catalog
        else {
            return Err(invalid);
        };
        let selected = entries
            .iter()
            .find(|entry| *observed == port && entry.id == input.plugin_id)
            .ok_or(invalid)?;
        let start = Instant::now();
        let (fresh, partial) = read_catalog(port, budget, *scope)?;
        let Some(current) = fresh.iter().find(|entry| entry.id == selected.id) else {
            return Ok((Vec::new(), partial));
        };
        if current.origin != selected.origin
            || current.summary_identity != selected.summary_identity
        {
            return Err((
                CodexCatalogStage::Catalog,
                CodexCatalogProblem::ConflictingEvidence,
            ));
        }
        let params = match &current.origin {
            ListingOrigin::Local(path) => json!({"marketplacePath":path,"pluginName":current.name}),
            ListingOrigin::Remote(id) => {
                json!({"remoteMarketplaceName":current.marketplace,"pluginName":id})
            }
        };
        let remaining = budget
            .checked_sub(start.elapsed())
            .filter(|value| !value.is_zero())
            .ok_or((CodexCatalogStage::Catalog, CodexCatalogProblem::TimedOut))?;
        let (entries, detail_partial) =
            read_provider(port, remaining, "plugin/read", params, false, |value| {
                decode_plugin_detail(value, current)
            })?;
        Ok((entries, partial || detail_partial))
    })
}

pub(crate) fn observe_skills(port: u16, consent: bool) -> CodexCatalogEvidence<CodexSkillEntry> {
    observe_read(port, consent, |port, budget| {
        read_provider(
            port,
            budget,
            "skills/list",
            json!({"cwds":[],"forceReload":false}),
            false,
            decode_skills,
        )
    })
}

pub(crate) fn observe_mcp(
    port: u16,
    consent: bool,
    thread_id: &str,
    server_name: &str,
    environment_id: Option<&str>,
) -> CodexCatalogEvidence<CodexMcpEntry> {
    observe_read(port, consent, |port, budget| {
        if !valid_thread_id(thread_id)
            || !safe_identifier(server_name)
            || environment_id.is_some_and(|id| !safe_identifier(id))
        {
            return Err((
                CodexCatalogStage::Catalog,
                CodexCatalogProblem::InvalidProtocol,
            ));
        }
        let mut params =
            json!({"threadId":thread_id,"serverName":server_name,"detail":"full","limit":1});
        if let Some(id) = environment_id {
            params["environmentId"] = json!(id);
        }
        read_provider(
            port,
            budget,
            "mcpServerStatus/list",
            params,
            false,
            |value| decode_mcp(value, thread_id, server_name, environment_id),
        )
    })
}

pub(crate) fn observe_subagents(
    input: &SubagentReadRequest,
) -> CodexCatalogEvidence<CodexSubagentEntry> {
    observe_read(input.port, input.consent, |port, budget| {
        if !valid_thread_id(&input.parent_thread_id) {
            return Err((
                CodexCatalogStage::Catalog,
                CodexCatalogProblem::InvalidProtocol,
            ));
        }
        read_provider(
            port,
            budget,
            "thread/list",
            json!({"parentThreadId": input.parent_thread_id, "limit": SUBAGENT_LIMIT, "useStateDbOnly": true, "sourceKinds": ["subAgentThreadSpawn"]}),
            true,
            |value| decode_subagents(value, &input.parent_thread_id),
        )
    })
}

pub(crate) fn observe_workspace_capacity(
    port: u16,
    consent: bool,
    workspace_root: &str,
) -> CodexCatalogEvidence<u64> {
    observe_read(port, consent, |port, budget| {
        read_provider(
            port,
            budget,
            "config/read",
            json!({"cwd":workspace_root,"includeLayers":false,"excludeOrigins":false}),
            false,
            decode_workspace_capacity,
        )
    })
}

pub(crate) fn observe_mcp_config(
    port: u16,
    consent: bool,
    workspace_root: &str,
) -> CodexCatalogEvidence<McpConfiguredEntry> {
    observe_read(port, consent, |port, budget| {
        read_provider(
            port,
            budget,
            "config/read",
            json!({"cwd":workspace_root,"includeLayers":false,"excludeOrigins":true}),
            false,
            decode_mcp_configuration,
        )
    })
}

fn observe_read<T>(
    port: u16,
    consent: bool,
    read: impl FnOnce(u16, Duration) -> CatalogRead<T>,
) -> CodexCatalogEvidence<T> {
    if !consent {
        return CodexCatalogEvidence::Unavailable {
            stage: CodexCatalogStage::Connection,
            problem: CodexCatalogProblem::ConsentRequired,
        };
    }
    if port == 0 {
        return CodexCatalogEvidence::Unavailable {
            stage: CodexCatalogStage::Connection,
            problem: CodexCatalogProblem::InvalidPort,
        };
    }
    match read(port, REQUEST_BUDGET) {
        Ok((entries, partial)) => CodexCatalogEvidence::Ready {
            port,
            observed_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|duration| duration.as_secs()),
            entries,
            partial,
        },
        Err((stage, problem)) => CodexCatalogEvidence::Unavailable { stage, problem },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    fn server(
        handler: impl FnOnce(WebSocket<TcpStream>) + Send + 'static,
    ) -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(CONNECT_BUDGET)).unwrap();
            stream.set_write_timeout(Some(CONNECT_BUDGET)).unwrap();
            handler(tungstenite::accept(stream).unwrap());
        });
        (port, worker)
    }

    fn read_request(socket: &mut WebSocket<TcpStream>) -> Value {
        let Message::Text(message) = socket.read().unwrap() else {
            panic!("expected text request");
        };
        serde_json::from_str(&message).unwrap()
    }

    fn send(socket: &mut WebSocket<TcpStream>, value: Value) {
        socket
            .send(Message::Text(value.to_string().into()))
            .unwrap();
    }

    fn initialize(socket: &mut WebSocket<TcpStream>) {
        initialize_for(
            socket,
            "plugin/list",
            json!({"cwds":[],"marketplaceKinds":["local"],"forceRefetch":false}),
        );
    }

    fn initialize_for(socket: &mut WebSocket<TcpStream>, method: &str, params: Value) {
        assert_eq!(
            read_request(socket),
            json!({
                "id": 1, "method": "initialize",
                "params": {
                    "clientInfo": {"name":"agentdesk","title":"AgentDesk","version":env!("CARGO_PKG_VERSION")},
                    "capabilities":{"experimentalApi":method == "thread/list"}
                }
            })
        );
        send(
            socket,
            json!({"method":"synthetic/notice","params":{"secret":"private-marker"}}),
        );
        send(
            socket,
            json!({"id":1,"result":{
                "userAgent":"fixture","platformFamily":"unix","platformOs":"linux","codexHome":"/private-marker"
            }}),
        );
        assert_eq!(read_request(socket), json!({"method":"initialized"}));
        assert_eq!(
            read_request(socket),
            json!({"id":2,"method":method,"params":params})
        );
    }

    fn entry() -> Value {
        json!({
            "id":"example@local","name":"example","version":"2.0.0","localVersion":"1.0.0",
            "installed":true,"installedAt":1767225600,"enabled":false,
            "source":{"type":"git","url":"https://private-marker.invalid","path":"private-marker"},
            "installPolicy":"AVAILABLE","installPolicySource":"WORKSPACE_SETTING","authPolicy":"ON_USE"
        })
    }

    fn subagent(parent: &str, id: &str) -> Value {
        json!({
            "id": id,
            "parentThreadId": parent,
            "sessionId": parent,
            "agentNickname": "fixture",
            "agentRole": "reviewer",
            "modelProvider": "fixture-provider",
            "model": "fixture/model",
            "reasoningEffort": "max",
            "ephemeral": true,
            "status": { "type": "active", "activeFlags": ["waitingOnApproval"] },
            "preview": "private-marker",
            "cwd": "/private-marker",
            "turns": [{"message": "private-marker"}]
        })
    }

    fn inspect(
        scope: PluginCatalogScope,
        id: &str,
        listings: Vec<Value>,
        detail: Option<(Value, Value)>,
    ) -> CodexCatalogEvidence<CodexPluginDetail> {
        use crate::{Desk, Request};
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = thread::spawn(move || {
            let respond = |method, params, result| {
                let (stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(CONNECT_BUDGET)).unwrap();
                let mut socket = tungstenite::accept(stream).unwrap();
                initialize_for(&mut socket, method, params);
                send(&mut socket, json!({"id":2,"result":result}));
                assert!(matches!(socket.read().unwrap(), Message::Close(_)));
            };
            for markets in listings {
                let params = match scope {
                    PluginCatalogScope::Local => {
                        json!({"cwds":[],"marketplaceKinds":["local"],"forceRefetch":false})
                    }
                    PluginCatalogScope::DefaultRemote => json!({"cwds":[],"forceRefetch":true}),
                    PluginCatalogScope::CuratedRemote => {
                        json!({"cwds":[],"marketplaceKinds":["vertical"],"forceRefetch":true})
                    }
                };
                respond("plugin/list", params, json!({"marketplaces":markets}));
            }
            if let Some((params, plugin)) = detail {
                respond("plugin/read", params, json!({"plugin":plugin}));
            }
        });
        let profile = tempfile::tempdir().unwrap();
        let mut desk = Desk::load(profile.path(), "en-US").unwrap();
        let catalog = desk
            .dispatch(Request::ObserveCodexCatalog(crate::CatalogRequest {
                port,
                consent: true,
                scope,
            }))
            .unwrap();
        assert!(
            !serde_json::to_string(&catalog)
                .unwrap()
                .contains("private-marker")
        );
        let request = |consent| Request::ObserveCodexPluginDetail {
            input: PluginDetailReadRequest {
                port,
                consent,
                plugin_id: id.to_owned(),
            },
        };
        assert!(matches!(
            desk.dispatch(request(false)).unwrap().codex_plugin_detail,
            Some(CodexCatalogEvidence::Unavailable {
                problem: CodexCatalogProblem::ConsentRequired,
                ..
            })
        ));
        let result = desk
            .dispatch(request(true))
            .unwrap()
            .codex_plugin_detail
            .unwrap();
        worker.join().unwrap();
        result
    }

    #[test]
    fn does_not_read_a_plugin_removed_from_the_local_catalog() {
        let evidence = inspect(
            PluginCatalogScope::Local,
            "example@local",
            vec![
                json!([{"name":"local","path":std::env::temp_dir(),"plugins":[entry()]}]),
                json!([]),
            ],
            None,
        );
        assert!(
            matches!(evidence, CodexCatalogEvidence::Ready { entries, partial: false, .. } if entries.is_empty())
        );
    }

    #[test]
    fn changed_sharing_role_blocks_detail_before_fetch() {
        let listing = |role: &str| {
            let mut plugin = entry();
            plugin["shareContext"] = json!({"remotePluginId":"private-marker", "sharePrincipals":[{
                "name":"private-marker", "principalId":"private-marker", "principalType":"workspace", "role":role
            }]});
            json!([{"name":"local","path":std::env::temp_dir(),"plugins":[plugin]}])
        };
        let result = inspect(
            PluginCatalogScope::Local,
            "example@local",
            vec![listing("editor"), listing("reader")],
            None,
        );
        assert!(matches!(
            result,
            CodexCatalogEvidence::Unavailable {
                problem: CodexCatalogProblem::ConflictingEvidence,
                ..
            }
        ));
    }

    #[test]
    fn rejects_installation_and_source_changes_during_inspection() {
        let path = std::env::temp_dir();
        let listing = |p: Value| json!([{"name":"local","path":path,"plugins":[p]}]);
        for (field, value) in [
            (
                "source",
                json!({"type":"git","url":"https://private-marker.invalid","path":"private-marker","refName":"other"}),
            ),
            (
                "source",
                json!({"type":"git","url":"https://other.invalid","path":"private-marker"}),
            ),
            ("installed", json!(false)),
            ("installedAt", json!(1767225601)),
            ("localVersion", json!("1.0.1")),
            ("version", json!("2.0.1")),
            (
                "shareContext",
                json!({"remotePluginId":"private-marker", "remoteVersion":"2.0.1"}),
            ),
            ("eligiblePlanTypes", json!(["private-marker"])),
        ] {
            let mut changed = entry();
            changed[field] = value;
            let result = inspect(
                PluginCatalogScope::Local,
                "example@local",
                vec![listing(entry()), listing(entry())],
                Some((
                    json!({"marketplacePath":path,"pluginName":"example"}),
                    json!({"marketplaceName":"local","marketplacePath":path,"summary":changed,"skills":[],"hooks":[],"mcpServers":[]}),
                )),
            );
            assert!(
                matches!(
                    result,
                    CodexCatalogEvidence::Unavailable {
                        problem: CodexCatalogProblem::ConflictingEvidence,
                        ..
                    }
                ),
                "{field}"
            );
            let result = inspect(
                PluginCatalogScope::Local,
                "example@local",
                vec![listing(entry()), listing(changed)],
                None,
            );
            assert!(
                matches!(
                    result,
                    CodexCatalogEvidence::Unavailable {
                        problem: CodexCatalogProblem::ConflictingEvidence,
                        ..
                    }
                ),
                "{field}"
            );
        }
    }

    #[test]
    fn rejects_replaced_or_ambiguous_remote_listings_before_detail() {
        let plugin = json!({"id":"review@curated","name":"review","version":"2.0","remotePluginId":"plugins~private-marker","source":{"type":"remote"},"installed":false,"enabled":false,"installPolicy":"AVAILABLE","authPolicy":"ON_USE"});
        let market = json!({"name":"curated","path":null,"plugins":[plugin]});
        let check = |markets, detail| {
            inspect(
                PluginCatalogScope::CuratedRemote,
                "review@curated",
                vec![json!([market]), markets],
                detail,
            )
        };
        assert!(matches!(
            check(json!([market, market]), None),
            CodexCatalogEvidence::Unavailable {
                problem: CodexCatalogProblem::Duplicate,
                ..
            }
        ));
        for (field, value) in [
            ("remotePluginId", json!("changed")),
            ("remotePluginId", Value::Null),
            ("version", json!("3.0")),
            ("source", json!({"type":"local","path":"/tmp"})),
        ] {
            let mut changed = market.clone();
            changed["plugins"][0][field] = value.clone();
            let bad = |result, expected| {
                assert!(matches!(
                    result,
                    CodexCatalogEvidence::Unavailable {
                        problem,
                        ..
                    } if problem == expected
                ))
            };
            bad(
                check(json!([changed]), None),
                if field == "source" || value.is_null() {
                    CodexCatalogProblem::InvalidProtocol
                } else {
                    CodexCatalogProblem::ConflictingEvidence
                },
            );
            bad(
                check(
                    json!([market]),
                    Some((
                        json!({"pluginName":"plugins~private-marker","remoteMarketplaceName":"curated"}),
                        json!({"marketplaceName":"curated","marketplacePath":null,"summary":changed["plugins"][0],"skills":[],"hooks":[],"mcpServers":[]}),
                    )),
                ),
                CodexCatalogProblem::ConflictingEvidence,
            );
        }
    }

    fn read_local_detail(
        reported_path: Option<std::path::PathBuf>,
    ) -> CodexCatalogEvidence<CodexPluginDetail> {
        let path = std::env::temp_dir().join("private-marker");
        let summary = json!({"id":"review@local","name":"review","installed":true,"enabled":false,"source":{"type":"local","path":"/private-marker"},"installPolicy":"AVAILABLE","authPolicy":"ON_USE"});
        let listing = json!([{"name":"local","path":path,"plugins":[summary]}]);
        inspect(
            PluginCatalogScope::Local,
            "review@local",
            vec![listing.clone(), listing],
            Some((
                json!({"marketplacePath":path,"pluginName":"review"}),
                json!({"marketplaceName":"local","marketplacePath":reported_path,
                "summary":summary,"skills":[{"name":"review:inspect","enabled":true,"description":"private-marker","path":"/private-marker"}, {"name":"unrelated:bad","enabled":true}],
                "mcpServers":["fixture-docs","/private-marker"],"hooks":[{"eventName":"preToolUse","key":"private-marker"}],"description":"private-marker"}),
            )),
        )
    }

    #[test]
    fn rejects_local_plugin_details_from_another_or_unspecified_marketplace() {
        for path in [None, Some(std::env::temp_dir().join("other-market"))] {
            assert!(matches!(
                read_local_detail(path),
                CodexCatalogEvidence::Unavailable {
                    stage: CodexCatalogStage::Catalog,
                    problem: CodexCatalogProblem::ConflictingEvidence,
                }
            ));
        }
    }

    #[test]
    fn reads_local_plugin_details_without_exposing_hook_keys_or_paths() {
        let evidence = read_local_detail(Some(std::env::temp_dir().join("private-marker")));
        let CodexCatalogEvidence::Ready {
            entries, partial, ..
        } = &evidence
        else {
            panic!("expected plugin detail");
        };
        assert!(*partial);
        assert_eq!(
            entries.as_slice(),
            &[CodexPluginDetail {
                plugin_id: "review@local".to_owned(),
                skills: vec![PluginDetailSkill {
                    name: "review:inspect".to_owned(),
                    enabled: true
                }],
                mcp_servers: vec!["fixture-docs".to_owned()],
                local_version: None,
                hook_events: vec!["preToolUse".to_owned()]
            }]
        );
        assert!(
            !serde_json::to_string(&evidence)
                .unwrap()
                .contains("private-marker")
        );
    }

    #[test]
    fn reads_configured_mcp_metadata_without_starting_or_disclosing_servers() {
        let root = "/fictional/workspace";
        let (port, worker) = server(move |mut socket| {
            initialize_for(
                &mut socket,
                "config/read",
                json!({"cwd":root,"includeLayers":false,"excludeOrigins":true}),
            );
            send(
                &mut socket,
                json!({"id":2,"result":{"config":{"mcp_servers":{
                "remote": {"url":"https://private-marker.invalid/mcp?key=private-marker","enabled":false,"http_headers":{"Authorization":"private-marker"}},
                "local": {"command":"/private-marker/tool","args":["private-marker"],"env":{"TOKEN":"private-marker"},"enabled":true,"environment_id":"fixture-env"},
                "unknown": {"enabled":null,"environment_id":"unsafe/private-marker"},
                "unsafe/private-marker": {"enabled":true}
            }}, "origins":{}}}),
            );
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        });
        let evidence = observe_mcp_config(port, true, root);
        worker.join().unwrap();
        let CodexCatalogEvidence::Ready {
            entries, partial, ..
        } = &evidence
        else {
            panic!("expected configuration metadata");
        };
        assert!(*partial);
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().any(|entry| entry.name == "local"
            && entry.enabled == Some(true)
            && entry.transport == McpTransport::Stdio
            && entry.environment_id.as_deref() == Some("fixture-env")));
        assert!(entries.iter().any(|entry| entry.name == "remote"
            && entry.enabled == Some(false)
            && entry.transport == McpTransport::Http));
        assert!(entries.iter().any(|entry| entry.name == "unknown"
            && entry.enabled.is_none()
            && entry.transport == McpTransport::Unknown
            && entry.environment_id.is_none()));
        assert!(
            !serde_json::to_string(&evidence)
                .unwrap()
                .contains("private-marker")
        );
    }

    #[test]
    fn missing_mcp_configuration_is_not_a_reported_empty_inventory() {
        let (entries, partial) = decode_mcp_configuration(json!({"config":{}})).unwrap();
        assert!(entries.is_empty() && partial);
        let (entries, partial) =
            decode_mcp_configuration(json!({"config":{"mcp_servers":{}}})).unwrap();
        assert!(entries.is_empty() && !partial);
    }

    #[test]
    fn observes_only_explicit_workspace_capacity_and_discards_private_config() {
        let root = "/fictional/workspace";
        let (port, worker) = server(move |mut socket| {
            initialize_for(
                &mut socket,
                "config/read",
                json!({"cwd":root,"includeLayers":false,"excludeOrigins":false}),
            );
            send(
                &mut socket,
                json!({"id":2,"result":{
                    "config":{"agents":{"max_concurrent_threads_per_session":2},"api_key":"private-marker"},
                    "origins":{"agents.max_concurrent_threads_per_session":{"name":{"type":"user","file":"/private-marker"},"version":"fictional"}},
                    "layers":[{"config":{"secret":"private-marker"}}]
                }}),
            );
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        });
        let evidence = observe_workspace_capacity(port, true, root);
        worker.join().unwrap();
        let CodexCatalogEvidence::Ready {
            ref entries,
            partial,
            ..
        } = evidence
        else {
            panic!("{evidence:?}");
        };
        assert_eq!(entries, &[2]);
        assert!(!partial);
        assert!(
            !serde_json::to_string(&evidence)
                .unwrap()
                .contains("private-marker")
        );
    }

    #[test]
    fn workspace_capacity_does_not_infer_defaults_or_invalid_limits() {
        for (limit, origin) in [
            (json!(4), json!({})),
            (
                json!(0),
                json!({"agents.max_concurrent_threads_per_session":{"version":"fixture"}}),
            ),
            (
                json!(-1),
                json!({"agents.max_concurrent_threads_per_session":{"version":"fixture"}}),
            ),
            (
                json!("4"),
                json!({"agents.max_concurrent_threads_per_session":{"version":"fixture"}}),
            ),
            (
                json!(9_007_199_254_740_992_u64),
                json!({"agents.max_concurrent_threads_per_session":{"version":"fixture"}}),
            ),
        ] {
            let (port, worker) = server(move |mut socket| {
                initialize_for(
                    &mut socket,
                    "config/read",
                    json!({"cwd":"/fictional/workspace","includeLayers":false,"excludeOrigins":false}),
                );
                send(
                    &mut socket,
                    json!({"id":2,"result":{"config":{"agents":{"max_concurrent_threads_per_session":limit}},"origins":origin}}),
                );
            });
            let evidence = observe_workspace_capacity(port, true, "/fictional/workspace");
            worker.join().unwrap();
            assert!(
                matches!(evidence, CodexCatalogEvidence::Ready { entries, partial: false, .. } if entries.is_empty())
            );
        }
    }

    #[test]
    fn workspace_capacity_requires_consent_before_connecting() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let evidence = observe_workspace_capacity(
            listener.local_addr().unwrap().port(),
            false,
            "/fictional/workspace",
        );
        assert!(matches!(
            evidence,
            CodexCatalogEvidence::Unavailable {
                problem: CodexCatalogProblem::ConsentRequired,
                ..
            }
        ));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn observes_direct_children_without_loading_turns_or_mutating_provider() {
        let parent = "11111111-2222-4333-8444-555555555555";
        let child = "22222222-2222-4333-8444-555555555555";
        let (port, worker) = server(move |mut socket| {
            initialize_for(
                &mut socket,
                "thread/list",
                json!({
                    "parentThreadId": parent, "limit": SUBAGENT_LIMIT,
                    "useStateDbOnly": true, "sourceKinds": ["subAgentThreadSpawn"]
                }),
            );
            send(
                &mut socket,
                json!({"id":2,"result":{"data":[subagent(parent, child)],"nextCursor":"opaque"}}),
            );
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        });
        let evidence = observe_subagents(&SubagentReadRequest {
            port,
            consent: true,
            parent_thread_id: parent.into(),
        });
        worker.join().unwrap();
        let CodexCatalogEvidence::Ready {
            ref entries,
            partial,
            ..
        } = evidence
        else {
            panic!("{evidence:?}")
        };
        assert!(partial);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, child);
        assert_eq!(
            entries[0].status,
            SubagentStatus::Active {
                active_flags: vec![SubagentActiveFlag::WaitingOnApproval]
            }
        );
        assert!(
            !serde_json::to_string(&evidence)
                .unwrap()
                .contains("private-marker")
        );
    }

    #[test]
    fn rejects_unscoped_children_and_duplicate_identity() {
        let parent = "11111111-2222-4333-8444-555555555555";
        let child = "22222222-2222-4333-8444-555555555555";
        let other = "33333333-2222-4333-8444-555555555555";
        assert_eq!(
            decode_subagents(
                json!({"data":[subagent(other, child)],"nextCursor":null}),
                parent
            ),
            Err(CodexCatalogProblem::InvalidProtocol)
        );
        assert_eq!(
            decode_subagents(
                json!({"data":[subagent(parent, child),subagent(parent, child)],"nextCursor":null}),
                parent
            ),
            Err(CodexCatalogProblem::Duplicate)
        );
        let mut future = subagent(parent, child);
        future["status"] = json!({"type":"futureStatus"});
        let (entries, partial) =
            decode_subagents(json!({"data":[future],"nextCursor":null}), parent).unwrap();
        assert!(!partial);
        assert_eq!(entries[0].status, SubagentStatus::Unknown);
    }

    #[test]
    fn observes_only_the_selected_mcp_server_and_redacts_provider_payloads() {
        let thread_id = "11111111-2222-4333-8444-555555555555";
        let (port, worker) = server(move |mut socket| {
            initialize_for(
                &mut socket,
                "mcpServerStatus/list",
                json!({
                    "threadId":thread_id,"serverName":"fixture","detail":"full","limit":1
                }),
            );
            send(
                &mut socket,
                json!({"id":2,"result":{"nextCursor":null,"data":[{
                    "name":"fixture", "runtimeStatus":"connected", "authStatus":"oAuth",
                    "httpOrigin":"https://fixture.invalid", "httpUrl":"https://user:private-marker@fixture.invalid/?token=private-marker",
                    "environmentId":null, "serverCapabilities":{"tools":{},"extensions":{"private-marker":true}},
                    "tools":{"fixture-tool":{"description":"private-marker"}}, "toolsError":null,
                    "resources":[{"uri":"file:///private-marker"}],"resourceTemplates":[],
                    "serverInfo":{"description":"private-marker"},"pluginId":"private-marker"
                }]}}),
            );
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        });
        let evidence = observe_mcp(port, true, thread_id, "fixture", None);
        let CodexCatalogEvidence::Ready {
            entries, partial, ..
        } = evidence
        else {
            panic!("{evidence:?}")
        };
        assert!(!partial);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].thread_id, thread_id);
        assert_eq!(
            entries[0].result,
            McpInspection::Observed {
                connection: Some(McpConnection::Connected),
                authentication: McpAuthentication::OAuth,
                transport: McpTransport::Http,
                capabilities_reported: true,
                tools: Some(1),
                resources: 1,
                resource_templates: 0
            }
        );
        let rendered = serde_json::to_string(&entries).unwrap();
        assert!(!rendered.contains("private-marker"));
        assert!(!rendered.contains("fixture.invalid"));
        worker.join().unwrap();
    }

    #[test]
    fn mcp_missing_and_wrong_scope_are_distinct_from_reported_empty_inventory() {
        let thread = "11111111-2222-4333-8444-555555555555";
        let requested = |data| {
            decode_mcp(
                json!({"data":data,"nextCursor":null}),
                thread,
                "fixture",
                Some("local"),
            )
        };
        let (missing, _) = requested(json!([])).unwrap();
        assert_eq!(missing[0].result, McpInspection::Missing);
        let row = |environment| {
            json!({"name":"fixture","environmentId":environment,
            "authStatus":"unknown","runtimeStatus":"failed","httpOrigin":null,
            "tools":{},"toolsError":"private-marker","resources":[],"resourceTemplates":[]})
        };
        let (failed, _) = requested(json!([row("local")])).unwrap();
        assert_eq!(
            failed[0].result,
            McpInspection::Observed {
                connection: Some(McpConnection::Failed),
                authentication: McpAuthentication::Unknown,
                transport: McpTransport::Stdio,
                capabilities_reported: false,
                tools: None,
                resources: 0,
                resource_templates: 0
            }
        );
        assert_eq!(
            requested(json!([row("other")])).unwrap_err(),
            CodexCatalogProblem::InvalidProtocol
        );
        assert!(matches!(
            observe_mcp(1, false, thread, "fixture", None),
            CodexCatalogEvidence::Unavailable {
                problem: CodexCatalogProblem::ConsentRequired,
                ..
            }
        ));
        assert!(matches!(
            observe_mcp(1, true, "", "fixture", None),
            CodexCatalogEvidence::Unavailable {
                problem: CodexCatalogProblem::InvalidProtocol,
                ..
            }
        ));
    }

    #[test]
    fn reads_curated_catalog_without_installing_or_exposing_remote_identity() {
        let (port, worker) = server(|mut socket| {
            initialize_for(
                &mut socket,
                "plugin/list",
                json!({"cwds":[],"marketplaceKinds":["vertical"],"forceRefetch":true}),
            );
            send(
                &mut socket,
                json!({"id":2,"result":{"marketplaces":[{"name":"curated","path":null,"plugins":[{
                "id":"review@curated","name":"review","version":"2.0.0","localVersion":null,"installed":false,"enabled":false,
                "source":{"type":"remote","id":"private-marker"},"remotePluginId":"private-marker","installPolicy":"AVAILABLE","authPolicy":"ON_USE","availability":"DISABLED_BY_ADMIN",
                "disabledReason":"private-marker","eligiblePlanTypes":["private-marker"]
            }]}],"marketplaceLoadErrors":[]}}),
            );
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        });
        let observed = observe(port, true, PluginCatalogScope::CuratedRemote);
        let CodexCatalogEvidence::Ready {
            entries, partial, ..
        } = observed
        else {
            panic!("{observed:?}")
        };
        assert!(!partial);
        let [entry] = entries.as_slice() else {
            panic!("expected one curated entry")
        };
        assert!(!entry.installed);
        assert_eq!(
            entry.availability,
            Some(PluginAvailability::DisabledByAdmin)
        );
        assert_eq!(entry.disabled_reason, Some(PluginDisabledReason::Unknown));
        assert_eq!(entry.local_version, None);
        assert_eq!(entry.installed_at, None);
        assert_eq!(entry.install_policy_source, None);
        assert!(
            !serde_json::to_string(entry)
                .unwrap()
                .contains("private-marker")
        );
        worker.join().unwrap();
    }

    #[test]
    fn performs_only_fixed_reads_and_discards_private_metadata() {
        let (port, worker) = server(|mut socket| {
            initialize(&mut socket);
            send(
                &mut socket,
                json!({"id":2,"result":{
                    "marketplaces":[{"name":"local","path":std::env::temp_dir().join("private-marker"),"plugins":[entry()]}],
                    "marketplaceLoadErrors":[{"message":"private-marker","path":"/private-marker"}]
                }}),
            );
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        });
        let observed = observe(port, true, PluginCatalogScope::Local);
        let CodexCatalogEvidence::Ready {
            entries,
            partial,
            observed_at,
            ..
        } = &observed
        else {
            panic!("{observed:?}");
        };
        assert!(*partial && observed_at.is_some());
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.advertised_version.as_deref(), Some("2.0.0"));
        assert_eq!(entry.local_version.as_deref(), Some("1.0.0"));
        assert!(entry.installed && !entry.enabled);
        assert_eq!(entry.disabled_reason, None);
        assert_eq!(entry.installed_at, Some(1_767_225_600));
        assert_eq!(
            entry.install_policy_source,
            Some(PluginInstallPolicySource::WorkspaceSetting)
        );
        assert_eq!(entry.source, SourceKind::GitSubdir);
        assert!(
            !serde_json::to_string(&observed)
                .unwrap()
                .contains("private-marker")
        );
        worker.join().unwrap();
    }

    #[test]
    fn reads_default_scope_skills_without_disclosing_paths_or_descriptions() {
        let (port, worker) = server(|mut socket| {
            initialize_for(
                &mut socket,
                "skills/list",
                json!({"cwds":[],"forceReload":false}),
            );
            send(
                &mut socket,
                json!({"id":2,"result":{"data":[{"cwd":"/private-marker","skills":[
                {"name":"review","description":"private-marker","path":"/private-marker","scope":"repo","enabled":false,"pluginId":"example@local"},
                {"name":"format","description":"private-marker","path":"/private-marker","scope":"user","enabled":true,"pluginId":null}
            ],"errors":[{"path":"/private-marker","message":"private-marker"}]}]}}),
            );
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        });
        let observed = observe_skills(port, true);
        let CodexCatalogEvidence::Ready {
            entries, partial, ..
        } = &observed
        else {
            panic!("{observed:?}");
        };
        assert!(*partial);
        assert_eq!(
            entries,
            &vec![
                CodexSkillEntry {
                    name: "review".into(),
                    scope: CodexSkillScope::Repo,
                    enabled: false,
                    plugin_id: Some("example@local".into())
                },
                CodexSkillEntry {
                    name: "format".into(),
                    scope: CodexSkillScope::User,
                    enabled: true,
                    plugin_id: None
                }
            ]
        );
        assert!(
            !serde_json::to_string(&observed)
                .unwrap()
                .contains("private-marker")
        );
        worker.join().unwrap();
    }

    #[test]
    fn skill_read_refuses_unknown_scope_and_multiple_working_directories() {
        for data in [
            json!([{"skills":[{"name":"review","scope":"unknown","enabled":true,"pluginId":null}],"errors":[]}]),
            json!([{"skills":[],"errors":[]},{"skills":[],"errors":[]}]),
        ] {
            let (port, worker) = server(move |mut socket| {
                initialize_for(
                    &mut socket,
                    "skills/list",
                    json!({"cwds":[],"forceReload":false}),
                );
                send(&mut socket, json!({"id":2,"result":{"data":data}}));
            });
            assert_eq!(
                observe_skills(port, true),
                CodexCatalogEvidence::Unavailable {
                    stage: CodexCatalogStage::Catalog,
                    problem: CodexCatalogProblem::InvalidProtocol
                }
            );
            worker.join().unwrap();
        }
    }

    #[test]
    fn declines_without_opening_connection() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            observe(
                listener.local_addr().unwrap().port(),
                false,
                PluginCatalogScope::Local
            ),
            CodexCatalogEvidence::Unavailable {
                stage: CodexCatalogStage::Connection,
                problem: CodexCatalogProblem::ConsentRequired
            }
        );
        assert_eq!(
            observe_skills(listener.local_addr().unwrap().port(), false),
            CodexCatalogEvidence::Unavailable {
                stage: CodexCatalogStage::Connection,
                problem: CodexCatalogProblem::ConsentRequired
            }
        );
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            observe(0, true, PluginCatalogScope::Local),
            CodexCatalogEvidence::Unavailable {
                stage: CodexCatalogStage::Connection,
                problem: CodexCatalogProblem::InvalidPort
            }
        );
    }

    #[test]
    fn declines_interactive_requests_without_reply() {
        let (port, worker) = server(|mut socket| {
            initialize(&mut socket);
            send(
                &mut socket,
                json!({"id":99,"method":"account/login","params":{"secret":"private-marker"}}),
            );
            assert!(matches!(socket.read().unwrap(), Message::Close(_)));
        });
        assert_eq!(
            observe(port, true, PluginCatalogScope::Local),
            CodexCatalogEvidence::Unavailable {
                stage: CodexCatalogStage::Catalog,
                problem: CodexCatalogProblem::InteractiveRequest
            }
        );
        worker.join().unwrap();
    }

    #[test]
    fn refuses_http_authentication_and_redirects() {
        for (status, expected) in [
            (401, CodexCatalogProblem::AuthenticationRequired),
            (403, CodexCatalogProblem::AuthenticationRequired),
            (302, CodexCatalogProblem::InvalidProtocol),
        ] {
            let redirected = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            redirected.set_nonblocking(true).unwrap();
            let address = redirected.local_addr().unwrap();
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let worker = thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(CONNECT_BUDGET)).unwrap();
                stream.set_write_timeout(Some(CONNECT_BUDGET)).unwrap();
                let accepted = tungstenite::accept_hdr(
                    stream,
                    |_: &tungstenite::handshake::server::Request,
                     _: tungstenite::handshake::server::Response| {
                        Err(tungstenite::http::Response::builder()
                            .status(status)
                            .header("Location", format!("ws://{address}/"))
                            .body(Some("fixture-private-marker".to_owned()))
                            .unwrap())
                    },
                );
                assert!(accepted.is_err());
            });
            assert_eq!(
                observe(port, true, PluginCatalogScope::Local),
                CodexCatalogEvidence::Unavailable {
                    stage: CodexCatalogStage::Connection,
                    problem: expected
                }
            );
            worker.join().unwrap();
            assert_eq!(
                redirected.accept().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
        }
    }

    #[test]
    fn reports_unavailable_method_without_raw_error() {
        let (port, worker) = server(|mut socket| {
            initialize(&mut socket);
            send(
                &mut socket,
                json!({"id":2,"error":{"code":-32601,"message":"private-marker"}}),
            );
        });
        assert_eq!(
            observe(port, true, PluginCatalogScope::Local),
            CodexCatalogEvidence::Unavailable {
                stage: CodexCatalogStage::Catalog,
                problem: CodexCatalogProblem::UnsupportedMethod
            }
        );
        worker.join().unwrap();
    }

    #[test]
    fn rejects_catalogs_that_do_not_match_the_consented_scope() {
        use crate::{Desk, Request};
        let profile = tempfile::tempdir().unwrap();
        let mut desk = Desk::load(profile.path(), "en-US").unwrap();
        let local = json!({"name":"local","path":std::env::temp_dir(),"plugins":[entry()]});
        let remote = json!({"name":"curated","path":null,"plugins":[]});
        let missing = json!({"name":"unknown","plugins":[]});
        for (kind, markets, valid) in [
            ("local", json!([local]), true),
            ("local", json!([local, remote]), false),
            ("vertical", json!([remote, local]), false),
            ("vertical", json!([missing]), false),
            (
                "local",
                json!([{"name":"local","path":"relative","plugins":[entry()]}]),
                false,
            ),
        ] {
            let (port, worker) = server(move |mut socket| {
                initialize_for(
                    &mut socket,
                    "plugin/list",
                    json!({"cwds":[],"marketplaceKinds":[kind],"forceRefetch":kind=="vertical"}),
                );
                send(
                    &mut socket,
                    json!({"id":2,"result":{"marketplaces":markets}}),
                );
            });
            let request = Request::ObserveCodexCatalog(crate::CatalogRequest {
                port,
                consent: true,
                scope: if kind == "local" {
                    PluginCatalogScope::Local
                } else {
                    PluginCatalogScope::CuratedRemote
                },
            });
            let snapshot = desk.dispatch(request).unwrap();
            worker.join().unwrap();
            let evidence = snapshot.codex_catalog.unwrap().evidence;
            if valid {
                assert!(
                    matches!(evidence, CodexCatalogEvidence::Ready { entries, .. } if entries.len()==1)
                );
                continue;
            }
            assert_eq!(
                evidence,
                CodexCatalogEvidence::Unavailable {
                    stage: CodexCatalogStage::Catalog,
                    problem: CodexCatalogProblem::InvalidProtocol,
                }
            );
        }
    }

    #[test]
    fn rejects_duplicate_provider_entries() {
        let (port, worker) = server(|mut socket| {
            initialize(&mut socket);
            send(
                &mut socket,
                json!({"id":2,"result":{"marketplaces":[{"name":"local","path":std::env::temp_dir(),"plugins":[entry(),entry()]}]}}),
            );
        });
        assert_eq!(
            observe(port, true, PluginCatalogScope::Local),
            CodexCatalogEvidence::Unavailable {
                stage: CodexCatalogStage::Catalog,
                problem: CodexCatalogProblem::Duplicate
            }
        );
        worker.join().unwrap();
    }

    #[test]
    fn stalls_are_bounded_by_request_deadline() {
        let (port, worker) = server(|mut socket| {
            let _ = read_request(&mut socket);
            thread::sleep(Duration::from_millis(350));
        });
        let started = Instant::now();
        assert_eq!(
            read_catalog(port, Duration::from_millis(150), PluginCatalogScope::Local),
            Err((CodexCatalogStage::Initialize, CodexCatalogProblem::TimedOut))
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        worker.join().unwrap();
    }
}
