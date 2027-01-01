//! `puc mcp-server` — expose every other subcommand as a tool over an MCP
//! (Model Context Protocol) stdio server, so an LLM agent can call the
//! calculators directly.
//!
//! Each tool runs the corresponding library entry point inside
//! [`crate::capture`], collecting its stdout/stderr output into the tool result
//! instead of letting it corrupt the stdio JSON-RPC stream. Tool-level failures
//! are returned as `isError` results (model-visible), not protocol errors.

use clap::ValueEnum;
use rmcp::handler::server::tool::{ToolCallContext, ToolRouter};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    AnnotateAble, CallToolRequestParams, CallToolResult, Content, ErrorCode, Implementation,
    ListResourcesResult, PaginatedRequestParams, RawResource, ReadResourceRequestParams,
    ReadResourceResult, ResourceContents, ServerCapabilities, ServerInfo,
};
use rmcp::schemars;
use rmcp::service::RequestContext;
use rmcp::transport::stdio;
use rmcp::{tool, tool_handler, tool_router, ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde::Deserialize;

use crate::calc::extreme::{ExtremeType, Speed};
use crate::calc::{ExplodeKind, SceneArg, Wave};
use crate::commands::{Coord, Extreme, Intercept, Ipp, Seml, Time};

/// Server-level orientation shown to MCP clients on connect.
const INSTRUCTIONS: &str = "植物大战僵尸终极计算器，可计算玉米炮和核武的落点与时机、僵尸极限坐标、\
    热过渡落点，以及运行 SEML 模拟和拦截指令。时间单位为厘秒 (cs)，列以炮为基准\
    （x 列灰烬 = x + 0.0875 列炮）。核武时机一律为生效时刻（种植阶段，看到上一刻末的僵尸位置）。\
    工具输出纯文本，失败时通过 isError 返回诊断信息。\
    读取 puc://docs/intercept 获取拦截指令语法，读取 puc://docs/seml 获取 SEML 语法，\
    读取 puc://docs/conventions 获取行称呼（收上行/收两行等）、时间基准与几何约定，\
    读取 puc://docs/examples 获取各计算器的求解示例。";

const INTERCEPT_URI: &str = "puc://docs/intercept";
const SEML_URI: &str = "puc://docs/seml";
const CONVENTIONS_URI: &str = "puc://docs/conventions";
const EXAMPLES_URI: &str = "puc://docs/examples";

/// Run the MCP stdio server, blocking until the client disconnects.
pub fn serve() -> Result<(), String> {
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("tokio runtime: {e}"))?;
    rt.block_on(async {
        let service = PucServer {
            tools: PucServer::tool_router(),
        }
        .serve(stdio())
        .await
        .map_err(|e| format!("serve: {e}"))?;
        service
            .waiting()
            .await
            .map_err(|e| format!("waiting: {e}"))?;
        Ok(())
    })
}

#[derive(Clone)]
struct PucServer {
    tools: ToolRouter<Self>,
}

// Use clap's enum spellings in both the JSON schema and the deserializer.
macro_rules! input_enums {
    ($($ty:ident => $field:literal),* $(,)?) => {$(
        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = String::deserialize(deserializer)?;
                Self::from_str(&value, true).map_err(|_| {
                    let choices = names::<Self>().join(", ");
                    serde::de::Error::custom(format!(
                        "invalid {} {value:?}, expected one of {choices}", $field
                    ))
                })
            }
        }

        impl schemars::JsonSchema for $ty {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                stringify!($ty).into()
            }
            fn inline_schema() -> bool {
                true
            }
            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::json_schema!({ "type": "string", "enum": names::<Self>() })
            }
        }
    )*};
}

fn names<T: ValueEnum>() -> Vec<String> {
    T::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|v| v.get_name().to_owned())
        .collect()
}

input_enums!(
    Wave => "wave",
    ExplodeKind => "kind",
    SceneArg => "scene",
    Speed => "speed",
    ExtremeType => "type",
);

// --- tools ------------------------------------------------------------------

#[tool_router]
impl PucServer {
    #[tool(
        name = "puc_intercept",
        description = "拦截计算器。用分号串联场地（de/pe/re）、wave、delay、doom、hit/nohit、max、imp 等指令。\
            每次调用都从默认状态开始，场地与波设置只在同一次调用内对后续指令生效。"
    )]
    fn puc_intercept(&self, Parameters(p): Parameters<Intercept>) -> CallToolResult {
        execute(|| p.run())
    }

    #[tool(
        name = "puc_coord",
        description = "落点计算器。给定爆炸生效时机，按僵尸类型和相对行计算落点列范围。\
            默认查询可出现的真实轨迹，指定 x 可假设僵尸位置并单独计算命中几何。"
    )]
    fn puc_coord(&self, Parameters(p): Parameters<Coord>) -> CallToolResult {
        execute(|| p.run())
    }

    #[tool(
        name = "puc_time",
        description = "时机计算器。给定炮或核武落点，计算可全收各行僵尸的爆炸生效时机窗口。\
            仅查询当前场地和波次中，僵尸能出现且爆炸可覆盖的目标行。"
    )]
    fn puc_time(&self, Parameters(p): Parameters<Time>) -> CallToolResult {
        execute(|| p.run())
    }

    #[tool(
        name = "puc_extreme",
        description = "给定僵尸类型和各段行走时间，计算极限坐标。\
            fast 求最靠前坐标，巨人另报正好不伤列。\
            slow 求最靠后坐标，巨人另报安全落点列（two_rows 收两行，three_rows_pe 后院收三行，three_rows_de 前院收三行）。"
    )]
    fn puc_extreme(&self, Parameters(p): Parameters<Extreme>) -> CallToolResult {
        execute(|| p.run())
    }

    #[tool(
        name = "puc_ipp",
        description = "热过渡计算器。计算炸虚落点和同收冰车、矿工的落点范围。"
    )]
    fn puc_ipp(&self, Parameters(p): Parameters<Ipp>) -> CallToolResult {
        execute(|| p.run())
    }

    #[tool(
        name = "puc_seml",
        description = "解析 SEML 场景，运行模拟器或计算用炮复用时机。\
            `smash` 按每只红眼计算砸率，同行的多个保护目标合并统计。\
            `survive` 每波为场景允许的每种僵尸生成 5 只，报告受击率和受击、未受击两组的平均血量。\
            死亡或受创 ≥ `hitThres`（默认 1800）即为受击。\
            `reuse` 只计算复用时机，不运行模拟器。\
            `content`（内联 SEML）与 `file`（路径）二选一，\
            `type` 可由首行 `#! <类型>` 指定。完整语法见 puc://docs/seml。"
    )]
    fn puc_seml(&self, Parameters(p): Parameters<Seml>) -> CallToolResult {
        execute(|| p.run())
    }
}

#[tool_handler(router = self.tools)]
impl ServerHandler for PucServer {
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        // rmcp rejects unknown fields before invoking a handler. Make parameter
        // mistakes visible to the model, leaving unknown tools to the protocol.
        let known = self.tools.has_route(&request.name);
        let call = ToolCallContext::new(self, request, context);
        match self.tools.call(call).await {
            Err(e) if known && e.code == ErrorCode::INVALID_PARAMS => {
                Ok(CallToolResult::error(vec![Content::text(e.message)]))
            }
            response => response,
        }
    }

    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new("puc", env!("CARGO_PKG_VERSION")))
        .with_instructions(INSTRUCTIONS.to_string())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult::with_all_items(vec![
            RawResource::new(INTERCEPT_URI, "intercept-grammar")
                .with_title("拦截指令语法")
                .with_description(
                    "puc_intercept 的分号分隔指令串（场地设置、wave/delay/\
                     doom/hit/nohit/max/imp）、取值范围与输出约定。",
                )
                .with_mime_type("text/markdown")
                .no_annotation(),
            RawResource::new(SEML_URI, "seml-grammar")
                .with_title("SEML 语法")
                .with_description(
                    "puc_seml 的 SEML 场景描述语法：测试参数、波长、用炮 / 用垫 / 用卡操作。",
                )
                .with_mime_type("text/markdown")
                .no_annotation(),
            RawResource::new(CONVENTIONS_URI, "conventions")
                .with_title("术语与约定")
                .with_description(
                    "各计算器共用的行称呼（收上行/收两行/拦三行等）、时间基准（炮等效与 AvZ）、\
                     灰烬与炮的落点换算及相关游戏机制。",
                )
                .with_mime_type("text/markdown")
                .no_annotation(),
            RawResource::new(EXAMPLES_URI, "examples")
                .with_title("求解示例")
                .with_description(
                    "用各计算器求解跳跳、屋顶 PDD、减速 PD、热过渡、I3PD 等问题的设定与最简解法。",
                )
                .with_mime_type("text/markdown")
                .no_annotation(),
        ]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResult, ErrorData> {
        let text = match request.uri.as_str() {
            INTERCEPT_URI => crate::docs::INTERCEPT,
            SEML_URI => crate::docs::SEML,
            CONVENTIONS_URI => crate::docs::CONVENTIONS,
            EXAMPLES_URI => crate::docs::EXAMPLES,
            other => {
                return Err(ErrorData::resource_not_found(
                    format!("unknown resource: {other}"),
                    None,
                ))
            }
        };
        Ok(ReadResourceResult::new(vec![ResourceContents::text(
            text,
            request.uri,
        )
        .with_mime_type("text/markdown")]))
    }
}

fn execute(run: impl FnOnce() -> Result<(), String>) -> CallToolResult {
    let (result, mut text, diag) = crate::capture(run);
    if !diag.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if result.is_ok() {
            text.push_str("\n--- warnings ---\n");
        }
        text.push_str(&diag);
    }
    match result {
        Ok(()) => {
            if text.is_empty() {
                text.push_str("(no output)");
            }
            CallToolResult::success(vec![Content::text(text)])
        }
        Err(message) => {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&message);
            CallToolResult::error(vec![Content::text(text)])
        }
    }
}
