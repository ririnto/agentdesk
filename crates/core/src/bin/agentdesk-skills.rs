use agentdesk_core::{SkillChannel, SkillRuntime};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
        GetPromptRequestParams, GetPromptResponse, GetPromptResult, ListPromptsResult,
        ListToolsResult, PaginatedRequestParams, Prompt, PromptMessage, Role, ServerCapabilities,
        ServerConfig, Tool,
    },
    service::RequestContext,
};
use serde_json::json;

struct Server {
    runtime: SkillRuntime,
}

fn unavailable() -> ErrorData {
    ErrorData::invalid_params("Skill unavailable", None)
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let builder = ServerCapabilities::builder();
        ServerConfig::new(match self.runtime.channel() {
            SkillChannel::ModelTool => builder.enable_tools().build(),
            SkillChannel::UserPrompt => builder.enable_prompts().build(),
        })
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        if self.runtime.channel() != SkillChannel::ModelTool
            || request.is_some_and(|r| r.cursor.is_some())
        {
            return Err(unavailable());
        }
        let tools = self
            .runtime
            .available()
            .into_iter()
            .map(|(name, description)| {
                Tool::new(
                    name,
                    description,
                    serde_json::Map::from_iter([
                        ("type".into(), json!("object")),
                        ("properties".into(), json!({})),
                        ("additionalProperties".into(), json!(false)),
                    ]),
                )
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if self.runtime.channel() != SkillChannel::ModelTool
            || request.arguments.is_some_and(|a| !a.is_empty())
        {
            return Err(unavailable());
        }
        let text = self.runtime.invoke(&request.name).ok_or_else(unavailable)?;
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
    }

    async fn list_prompts(
        &self,
        request: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        if self.runtime.channel() != SkillChannel::UserPrompt
            || request.is_some_and(|r| r.cursor.is_some())
        {
            return Err(unavailable());
        }
        let prompts = self
            .runtime
            .available()
            .into_iter()
            .map(|(name, description)| Prompt::new(name, Some(description), None))
            .collect();
        Ok(ListPromptsResult::with_all_items(prompts))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        if self.runtime.channel() != SkillChannel::UserPrompt
            || request.arguments.is_some_and(|a| !a.is_empty())
        {
            return Err(unavailable());
        }
        let text = self.runtime.invoke(&request.name).ok_or_else(unavailable)?;
        Ok(GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)]).into())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), &'static str> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let usage = "Usage: agentdesk-skills <tools|prompts> <absolute-project-folder>";
    let [mode, root] = args.as_slice() else {
        return Err(usage);
    };
    let channel = match mode.as_str() {
        "tools" => SkillChannel::ModelTool,
        "prompts" => SkillChannel::UserPrompt,
        _ => return Err(usage),
    };
    let runtime = SkillRuntime::open(root, channel).ok_or("Project unavailable")?;
    let server = Server { runtime }
        .serve(rmcp::transport::stdio_pipes())
        .await
        .map_err(|_| "Could not initialize skill server")?;
    server.waiting().await.map_err(|_| "Skill server stopped")?;
    Ok(())
}
