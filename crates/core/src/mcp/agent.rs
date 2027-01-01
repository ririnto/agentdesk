use super::{Broker, CallToolRequestParams, Checkout, Invocation, Problem, Session, Upstream};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CacheScope, CallToolResponse, ListToolsResult, PaginatedRequestParams,
        ProgressNotificationParam, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
};
use tokio_util::sync::CancellationToken;

/// Attach to a host-owned, private transport. No downstream message selects a lease.
pub struct Agent {
    upstream: Weak<Upstream>,
    checkout: Option<Arc<Checkout>>,
    pub(super) server: String,
    pub(super) grants: BTreeMap<String, CancellationToken>,
    pub(super) trace: Option<super::native::Trace>,
}

impl Broker {
    pub fn agent(&self, session: &Session, id: &str) -> Result<Agent, Problem> {
        let lease = self.authorized(session, id)?;
        Ok(Agent {
            server: lease.name.clone(),
            upstream: Arc::downgrade(&lease.upstream),
            checkout: lease.checkout.clone(),
            grants: lease.grants.clone(),
            trace: None,
        })
    }
}
impl Upstream {
    pub(super) fn invoke(
        &self,
        checkout: Option<&Checkout>,
        grant: &CancellationToken,
        tool: &str,
        mut args: serde_json::Map<String, serde_json::Value>,
    ) -> Result<Invocation, Problem> {
        if let Some(checkout) = checkout {
            checkout.route(tool, &mut args)?;
        }
        Ok(self.client.service().start(
            self.client.peer().clone(),
            grant.clone(),
            CallToolRequestParams::new(tool.to_owned()).with_arguments(args),
        ))
    }
}
fn denied() -> ErrorData {
    ErrorData::invalid_params("Tool unavailable", None)
}
impl Agent {
    fn current(&self) -> Result<Arc<Upstream>, ErrorData> {
        self.upstream
            .upgrade()
            .filter(|server| !server.closed())
            .ok_or_else(denied)
    }
    fn grant(&self, name: &str) -> Option<&CancellationToken> {
        self.grants.get(name).filter(|grant| !grant.is_cancelled())
    }
}
impl ServerHandler for Agent {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        if request.is_some_and(|req| req.cursor.is_some()) {
            return Err(denied());
        }
        let tools = self
            .current()?
            .tools
            .values()
            .filter(|tool| self.grant(&tool.name).is_some())
            .map(|tool| {
                Tool::new_with_raw(
                    tool.name.clone(),
                    tool.description.clone(),
                    tool.input_schema.clone(),
                )
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools)
            .with_cache_scope(CacheScope::Private)
            .with_ttl_ms(0))
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if request.request_state.is_some() || request.input_responses.is_some() {
            return Err(denied());
        }
        let grant = self.grant(&request.name).ok_or_else(denied)?;
        let invocation = self
            .current()?
            .invoke(
                self.checkout.as_deref(),
                grant,
                &request.name,
                request.arguments.unwrap_or_default(),
            )
            .map_err(|_| denied())?;
        let observed = self
            .trace
            .as_ref()
            .and_then(|trace| trace.begin(&request.name));
        let mut progress = invocation.progress.clone();
        let response = invocation.result();
        tokio::pin!(response);
        let token = ctx.meta.get_progress_token();
        loop {
            tokio::select! {
                biased;
                _ = ctx.ct.cancelled() => return Err(denied()),
                _ = grant.cancelled() => return Err(denied()),
                result = &mut response => {
                    if let Some((trace, index)) = observed {
                        trace.finish(index, result.as_ref().is_ok_and(|reply| reply.is_error != Some(true)));
                    }
                    let mut reply = result.map_err(|_| ErrorData::internal_error("Tool call failed",None))?;
                    reply.meta = None;
                    return Ok(reply.into());
                }
                Ok(()) = progress.changed(), if token.is_some() => {
                    let value = *progress.borrow_and_update();
                    if let (Some(token),Some(value)) = (&token,value) {
                        let mut progress = ProgressNotificationParam::new(token.clone(),value.completed);
                        progress.total = value.total;
                        ctx.peer.notify_progress(progress).await.map_err(|_| denied())?;
                    }
                }
            }
        }
    }
}
