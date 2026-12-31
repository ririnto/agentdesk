use super::{DEADLINE, Problem};
use rmcp::{
    ClientHandler, Peer, RoleClient, ServiceError,
    model::{
        CallToolRequestParams, CallToolResult, ClientRequest, ProgressNotificationParam, Request,
        ServerResult,
    },
    service::{NotificationContext, PeerRequestOptions},
};
use tokio::sync::{broadcast, oneshot, watch};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(super) struct Routing {
    progress: broadcast::Sender<ProgressNotificationParam>,
    pub invalidated: CancellationToken,
}

impl Default for Routing {
    fn default() -> Self {
        Self {
            progress: broadcast::channel(256).0,
            invalidated: CancellationToken::new(),
        }
    }
}
impl ClientHandler for Routing {
    async fn on_progress(
        &self,
        event: ProgressNotificationParam,
        _: NotificationContext<RoleClient>,
    ) {
        let _ = self.progress.send(event);
    }
    async fn on_tool_list_changed(&self, _: NotificationContext<RoleClient>) {
        self.invalidated.cancel();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub completed: f64,
    pub total: Option<f64>,
}

/// Dropping a pending call cancels only its upstream request.
pub struct Invocation {
    result: oneshot::Receiver<Result<CallToolResult, Problem>>,
    pub progress: watch::Receiver<Option<Progress>>,
}
impl Invocation {
    pub async fn result(self) -> Result<CallToolResult, Problem> {
        self.result.await.unwrap_or(Err(Problem::Unavailable))
    }
}

impl Routing {
    pub(super) fn start(
        &self,
        peer: Peer<RoleClient>,
        grant: CancellationToken,
        params: CallToolRequestParams,
    ) -> Invocation {
        let (mut reply, result) = oneshot::channel();
        let (updates, progress) = watch::channel(None);
        let mut events = self.progress.subscribe();
        let stale = self.invalidated.clone();
        tokio::spawn(async move {
            if grant.is_cancelled() || stale.is_cancelled() || reply.is_closed() {
                let _ = reply.send(Err(Problem::Denied));
                return;
            }
            let request = ClientRequest::CallToolRequest(Request::new(params));
            let Ok(mut handle) = peer
                .send_cancellable_request(request, PeerRequestOptions::no_options())
                .await
            else {
                stale.cancel();
                return;
            };
            let deadline = tokio::time::sleep(DEADLINE);
            tokio::pin!(deadline);
            let error = loop {
                tokio::select! {
                    biased;
                    _ = grant.cancelled() => break Problem::Denied,
                    _ = stale.cancelled() => break Problem::Stale,
                    _ = reply.closed() => break Problem::Denied,
                    _ = &mut deadline => break Problem::Timeout,
                    response = &mut handle.rx => {
                        let outcome = match response {
                            Ok(Ok(ServerResult::CallToolResult(result))) => Ok(result),
                            Ok(Ok(ServerResult::InputRequiredResult(_))) => Err(Problem::Denied),
                            Ok(Err(ServiceError::McpError(_) | ServiceError::Cancelled { .. })) => Err(Problem::Unavailable),
                            _ => {
                                stale.cancel();
                                Err(Problem::Unavailable)
                            }
                        };
                        let _ = reply.send(outcome);
                        return;
                    }
                    Ok(event) = events.recv() => {
                        if event.progress_token == handle.progress_token {
                            updates.send_replace(Some(Progress { completed: event.progress, total: event.total }));
                        }
                    }
                }
            };
            let _ = reply.send(Err(error));
            let _ = handle.cancel(None).await;
        });
        Invocation { result, progress }
    }
}
