use mcp_studio_core::{
    baseline::{
        calls::{self, CallOffer, CallPlan, CallRunner, ConfirmedCalls, SaveCall, SaveReport},
        Baseline, BaselineComparison,
    },
    client_formats::{self, ClientSource},
    client_import::{self, ConfigSource, ImportCandidate, ImportSummary},
    client_requests::{self, ClientAnswer, ClientRequest, SamplingSuggestion},
    client_routes::{
        self, ClientEntries, EntryRef, RouteContext, RoutePreview, RouteResult, UnrouteResult,
    },
    collections::{CollectionNode, CollectionTree, ImportReport, SavedRequest, SavedRequestInput},
    compare::{self, EvalEvent, Variant},
    docs_gen::{self, DocsInput},
    environments::{Environment, EnvironmentInput},
    events::{LogEvent, MessageRecord},
    explorer::{
        self, CompletionTarget, Completions, PromptInfo, ResourceInfo, ResourceTemplateInfo,
        ServerDetails, ToolInfo,
    },
    flow::{self, Flow, FlowValidation, ToolCatalog},
    flow_gen::{self, GeneratedFlow},
    flow_live::{ConfiguredModels, SessionTools},
    flow_replay::ReplayTools,
    flow_run::{self, Decision, FlowEngine, RunRequest, ToolPolicy},
    flow_runs::{FlowRun, RunSummary},
    flow_yaml,
    flows::FlowRecord,
    history::{HistoryEntry, HistoryFilter},
    lint::{self, LintReport},
    llm::{
        CompletionRequest, Message, ProviderSettings, ProviderStatus, ProviderTestResult,
        OPENAI_KEY_NAME,
    },
    mcp_registry::{self, McpRegistryClient, McpRegistryPage},
    message_store::{
        check_response, query_messages, MessageFilter, ResponseCheck, RetentionPolicy,
    },
    metering::{self, ContextCost, SessionUsage},
    mock::{
        self,
        entries::{MockEntry, MockPayloads},
        Mock, MockOptions,
    },
    model::{AppInfo, JsonValue},
    oauth,
    otlp::{ExportConfig, ExportStatus},
    prices::Price,
    proxy::ProxyInfo,
    registry::{ServerDefinition, ServerInput},
    secrets::{self, references_in},
    session::{SessionState, ToolCallRequest, ToolCallResult},
    session_file::{self, MaskedCounts, MaskingRules, SessionExportPreview, SessionSummary},
    storage::{self, StorageInfo},
    test_suites::{TestSuite, TestSuiteInput},
    tokens::{self, CountingStatus},
    tool_definitions::DefinitionChanges,
    trace::{query_spans, Span, SpanFilter},
    update::UpdateInfo,
    workspace::{self, WorkspaceChanges},
};
use std::collections::BTreeMap;
use std::sync::Arc;

use mcp_studio_core::oauth::UrlOpener;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::UpdaterExt;

use crate::{
    error::{CommandError, CommandResult},
    AppState,
};

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo::current()
}

/// One page of the MCP Registry. Only the **Browse registry** page calls it.
#[tauri::command]
pub async fn mcp_registry_list(
    state: State<'_, AppState>,
    search: Option<String>,
    cursor: Option<String>,
) -> CommandResult<McpRegistryPage> {
    let address = mcp_registry::load_address(&state.settings).await?;
    McpRegistryClient::new(&address)
        .list(search.as_deref(), cursor.as_deref())
        .await
        .map_err(|e| CommandError(e.to_string()))
}

/// The address of the registry that is asked.
#[tauri::command]
pub async fn mcp_registry_address(state: State<'_, AppState>) -> CommandResult<String> {
    Ok(mcp_registry::load_address(&state.settings).await?)
}

/// Stores the address of the registry; an empty one brings the official one back. Sends no request.
#[tauri::command]
pub async fn mcp_registry_set_address(
    state: State<'_, AppState>,
    address: String,
) -> CommandResult<String> {
    mcp_registry::save_address(&state.settings, &address)
        .await
        .map_err(|e| CommandError(e.to_string()))
}

/// Opens the repository link of a registry entry in the browser, only for `https` addresses.
#[tauri::command]
pub fn mcp_registry_open_link(app: AppHandle, url: String) -> CommandResult<()> {
    let url = mcp_registry::https_link(&url).map_err(CommandError)?;
    crate::sink::BrowserOpener { app }
        .open(url.as_str())
        .map_err(CommandError)
}

/// Asks the update server whether a newer version exists. The update is kept for [`update_install`].
#[tauri::command]
pub async fn update_check(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<Option<UpdateInfo>> {
    let update = app
        .updater()
        .map_err(|e| CommandError(e.to_string()))?
        .check()
        .await
        .map_err(|e| CommandError(format!("Could not check for updates: {e}")))?;
    let info = update.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        current_version: u.current_version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
    });
    *state.pending_update.lock().unwrap() = update;
    Ok(info)
}

/// Downloads and installs the update found by the last check. The app restarts to finish it.
#[tauri::command]
pub async fn update_install(app: AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    let update = state.pending_update.lock().unwrap().take();
    let Some(update) = update else {
        return Err(CommandError(
            "There is no update to install; check for updates first".into(),
        ));
    };
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| CommandError(format!("Could not install the update: {e}")))?;
    app.restart()
}

#[tauri::command]
pub async fn spans_query(
    state: State<'_, AppState>,
    filter: SpanFilter,
) -> CommandResult<Vec<Span>> {
    Ok(query_spans(&state.db, &filter).await?)
}

async fn counting_model(state: &AppState) -> CommandResult<String> {
    Ok(state
        .settings
        .get(tokens::COUNTING_MODEL_SETTING)
        .await?
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| mcp_studio_llm::DEFAULT_MODEL.to_owned()))
}

#[tauri::command]
pub async fn token_counting_status(state: State<'_, AppState>) -> CommandResult<CountingStatus> {
    Ok(CountingStatus {
        model: counting_model(&state).await?,
        has_key: state.secrets.get(tokens::ANTHROPIC_KEY_NAME)?.is_some(),
    })
}

#[tauri::command]
pub async fn token_counting_set_model(
    state: State<'_, AppState>,
    model: String,
) -> CommandResult<()> {
    Ok(state
        .settings
        .set(tokens::COUNTING_MODEL_SETTING, model.trim())
        .await?)
}

/// Which providers are set up: their addresses and whether API keys are stored.
#[tauri::command]
pub async fn provider_status(state: State<'_, AppState>) -> CommandResult<ProviderStatus> {
    Ok(ProviderStatus {
        settings: mcp_studio_llm::load_settings(&state.settings).await?,
        anthropic_key: state.secrets.get(tokens::ANTHROPIC_KEY_NAME)?.is_some(),
        openai_key: state.secrets.get(OPENAI_KEY_NAME)?.is_some(),
    })
}

#[tauri::command]
pub async fn provider_set_settings(
    state: State<'_, AppState>,
    settings: ProviderSettings,
) -> CommandResult<ProviderSettings> {
    Ok(mcp_studio_llm::save_settings(&state.settings, settings).await?)
}

/// Stores the API key of a provider (`anthropic` or `openai`) in the OS keyring, or removes it
/// when `key` is empty or missing.
#[tauri::command]
pub fn provider_set_key(
    state: State<'_, AppState>,
    provider: String,
    key: Option<String>,
) -> CommandResult<()> {
    let name = match provider.as_str() {
        "anthropic" => tokens::ANTHROPIC_KEY_NAME,
        "openai" => OPENAI_KEY_NAME,
        other => return Err(CommandError(format!("{other} does not use an API key"))),
    };
    match key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()) {
        Some(key) => state.secrets.set(name, &key)?,
        None => state.secrets.delete(name)?,
    }
    Ok(())
}

/// The models installed in the configured Ollama.
#[tauri::command]
pub async fn ollama_models(state: State<'_, AppState>) -> CommandResult<Vec<String>> {
    let settings = mcp_studio_llm::load_settings(&state.settings).await?;
    mcp_studio_llm::ollama_models(&settings.ollama_url)
        .await
        .map_err(|e| CommandError(e.message))
}

/// Sends a tiny request to the provider of `model` (for example `ollama:llama3.1:8b`) to check
/// that the address, the key, and the model work.
#[tauri::command]
pub async fn provider_test(
    state: State<'_, AppState>,
    model: String,
) -> CommandResult<ProviderTestResult> {
    let settings = mcp_studio_llm::load_settings(&state.settings).await?;
    let resolved = mcp_studio_llm::resolve(&settings, state.secrets.as_ref(), &model)
        .map_err(|e| CommandError(e.message))?;
    let mut request = CompletionRequest::new(
        resolved.model,
        vec![Message::user("Reply with the single word OK.")],
    );
    request.max_tokens = 16;
    request.temperature = Some(0.0);
    let completion = resolved
        .provider
        .complete(&request)
        .await
        .map_err(|e| CommandError(e.message))?;
    Ok(ProviderTestResult {
        model: completion.model.clone(),
        reply: completion.text(),
        usage: completion.usage,
    })
}

/// Asks Anthropic for the exact token count of a stored message and saves it. Sends the message's
/// (secret-masked) content to Anthropic, so it only runs when the user asks for it.
#[tauri::command]
pub async fn message_count_exact(
    state: State<'_, AppState>,
    message_id: u32,
) -> CommandResult<u32> {
    let Some(key) = state.secrets.get(tokens::ANTHROPIC_KEY_NAME)? else {
        return Err(CommandError(
            "Add an Anthropic API key on the Providers page to count tokens exactly".into(),
        ));
    };
    let counter = mcp_studio_llm::AnthropicCounter::new(key, counting_model(&state).await?);
    Ok(tokens::count_message_exact(&state.db, &counter, i64::from(message_id)).await?)
}

/// The limits after which recorded history is deleted.
#[tauri::command]
pub async fn retention_get(state: State<'_, AppState>) -> CommandResult<RetentionPolicy> {
    Ok(storage::load_policy(&state.settings).await?)
}

/// Stores the limits and applies them right away.
#[tauri::command]
pub async fn retention_set(
    state: State<'_, AppState>,
    policy: RetentionPolicy,
) -> CommandResult<RetentionPolicy> {
    let policy = storage::save_policy(&state.settings, policy).await?;
    storage::apply_policy(&state.db, policy).await?;
    Ok(policy)
}

#[tauri::command]
pub async fn storage_info(state: State<'_, AppState>) -> CommandResult<StorageInfo> {
    Ok(storage::storage_info(&state.db).await?)
}

/// Writes servers, environments, collections, flows, test suites and prices to one file.
/// The file names the secrets they use but holds none of their values.
#[tauri::command]
pub async fn workspace_export(state: State<'_, AppState>, path: String) -> CommandResult<()> {
    let bundle = workspace::export(&state.db).await?;
    std::fs::write(&path, bundle).map_err(|e| CommandError(format!("could not write {path}: {e}")))
}

/// What importing the file would add and replace. Changes nothing.
#[tauri::command]
pub async fn workspace_preview(
    state: State<'_, AppState>,
    path: String,
) -> CommandResult<WorkspaceChanges> {
    let bundle = read_workspace_file(&path)?;
    Ok(workspace::preview(&state.db, state.secrets.as_ref(), &bundle).await?)
}

/// Adds and replaces what the file holds; nothing is deleted.
#[tauri::command]
pub async fn workspace_import(
    state: State<'_, AppState>,
    path: String,
) -> CommandResult<WorkspaceChanges> {
    let bundle = read_workspace_file(&path)?;
    Ok(workspace::import(&state.db, state.secrets.as_ref(), &bundle).await?)
}

fn read_workspace_file(path: &str) -> CommandResult<String> {
    std::fs::read_to_string(path).map_err(|e| CommandError(format!("could not read {path}: {e}")))
}

/// Deletes all recorded messages and the tool call history. Returns the number of messages.
#[tauri::command]
pub async fn history_delete_all(state: State<'_, AppState>) -> CommandResult<u64> {
    Ok(storage::delete_history(&state.db).await?)
}

#[tauri::command]
pub async fn trace_export_config(state: State<'_, AppState>) -> CommandResult<ExportConfig> {
    Ok(state.trace_exporter.config().await?)
}

#[tauri::command]
pub async fn trace_export_set_config(
    state: State<'_, AppState>,
    config: ExportConfig,
) -> CommandResult<ExportConfig> {
    Ok(state.trace_exporter.set_config(config).await?)
}

#[tauri::command]
pub fn trace_export_status(state: State<'_, AppState>) -> ExportStatus {
    state.trace_exporter.status()
}

/// Sends the waiting spans now instead of at the next interval.
#[tauri::command]
pub async fn trace_export_now(state: State<'_, AppState>) -> CommandResult<ExportStatus> {
    Ok(state.trace_exporter.export_now().await)
}

#[tauri::command]
pub async fn flow_list(state: State<'_, AppState>) -> CommandResult<Vec<FlowRecord>> {
    Ok(state.flows.list().await?)
}

#[tauri::command]
pub async fn flow_get(state: State<'_, AppState>, id: String) -> CommandResult<FlowRecord> {
    Ok(state.flows.get(&id).await?)
}

/// Creates a flow (`id` is null) or replaces an existing one.
#[tauri::command]
pub async fn flow_save(
    state: State<'_, AppState>,
    id: Option<String>,
    flow: Flow,
) -> CommandResult<FlowRecord> {
    Ok(state.flows.save(id.as_deref(), flow).await?)
}

#[tauri::command]
pub async fn flow_delete(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.flows.delete(&id).await?)
}

/// Writes a flow as a YAML file.
#[tauri::command]
pub async fn flow_export(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> CommandResult<()> {
    let yaml = state.flows.export_yaml(&id).await?;
    std::fs::write(&path, yaml).map_err(|e| CommandError(format!("could not write {path}: {e}")))
}

/// Adds the flow in a YAML file to the library.
#[tauri::command]
pub async fn flow_import(state: State<'_, AppState>, path: String) -> CommandResult<FlowRecord> {
    let yaml = std::fs::read_to_string(&path)
        .map_err(|e| CommandError(format!("could not read {path}: {e}")))?;
    Ok(state.flows.import_yaml(&yaml).await?)
}

/// Starts a run in the background and returns at once; progress arrives as `flow://event` events
/// and tool calls wait for the user in `flow://confirm`. The caller chooses `run_id` so it can
/// listen before the run begins. Pass `flow` to run an unsaved flow; otherwise `flow_id` is run.
#[tauri::command]
pub async fn flow_run_start(
    app: AppHandle,
    state: State<'_, AppState>,
    run_id: String,
    flow_id: Option<String>,
    flow: Option<Flow>,
    inputs: JsonValue,
    environment_id: Option<String>,
) -> CommandResult<()> {
    let (flow_id, flow) = match (flow, flow_id) {
        (Some(flow), id) => (id, flow),
        (None, Some(id)) => {
            let record = state.flows.get(&id).await?;
            (Some(id), record.flow)
        }
        (None, None) => return Err(CommandError("choose a flow to run".into())),
    };
    let inputs = match inputs.0 {
        serde_json::Value::Object(map) => map,
        serde_json::Value::Null => serde_json::Map::new(),
        _ => return Err(CommandError("the inputs must be an object".into())),
    };
    if state.running_flows.lock().unwrap().contains_key(&run_id) {
        return Err(CommandError("this run is already going".into()));
    }
    let tools = Arc::new(SessionTools {
        sessions: state.sessions.clone(),
        registry: state.registry.clone(),
        environment_id,
    });
    spawn_run(
        &app,
        &state,
        tools,
        RunRequest {
            run_id,
            flow_id,
            flow,
            inputs,
            replay_of: None,
        },
    )
    .await
}

/// Starts a run in the background with the given way of calling tools.
async fn spawn_run(
    app: &AppHandle,
    state: &State<'_, AppState>,
    tools: Arc<dyn flow_run::ToolRunner>,
    request: RunRequest,
) -> CommandResult<()> {
    if state
        .running_flows
        .lock()
        .unwrap()
        .contains_key(&request.run_id)
    {
        return Err(CommandError("this run is already going".into()));
    }
    let settings = mcp_studio_llm::load_settings(&state.settings).await?;
    let engine = FlowEngine::new(
        state.db.clone(),
        tools,
        Arc::new(ConfiguredModels {
            settings,
            secrets: state.secrets.clone(),
            resolver: |settings, secrets, model| {
                mcp_studio_llm::resolve(settings, secrets, model)
                    .map(|resolved| (resolved.provider, resolved.model))
            },
        }),
        Arc::new(crate::flow_runtime::AskInWebview {
            app: app.clone(),
            confirmations: state.confirmations.clone(),
        }),
        Arc::new(crate::flow_runtime::EmitProgress { app: app.clone() }),
    );
    let cancel = tokio_util::sync::CancellationToken::new();
    let run_id = request.run_id.clone();
    state
        .running_flows
        .lock()
        .unwrap()
        .insert(run_id.clone(), cancel.clone());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = engine.run(request, cancel).await;
        if let Some(state) = app.try_state::<AppState>() {
            state.running_flows.lock().unwrap().remove(&run_id);
        }
    });
    Ok(())
}

/// Replays a run: the flow runs again, but tool calls are answered from what the original run
/// recorded, so no tool is called and nothing needs confirmation. Model calls run live. With
/// `use_current_flow` the flow in the library is replayed instead of the one the run started with.
#[tauri::command]
pub async fn flow_run_replay(
    app: AppHandle,
    state: State<'_, AppState>,
    run_id: String,
    source_run_id: String,
    use_current_flow: bool,
    environment_id: Option<String>,
) -> CommandResult<()> {
    let source = state.flow_runs.get(&source_run_id).await?;
    let flow = if use_current_flow {
        match &source.flow_id {
            Some(id) => state.flows.get(id).await?.flow,
            None => {
                return Err(CommandError(
                    "this run has no flow in the library to replay with".into(),
                ))
            }
        }
    } else {
        source.flow.clone()
    };
    // Servers that are still around describe their tools; otherwise the record does.
    let live = Arc::new(SessionTools {
        sessions: state.sessions.clone(),
        registry: state.registry.clone(),
        environment_id,
    });
    let tools = Arc::new(ReplayTools::new(&source.calls, Some(live)));
    let inputs = source.inputs.0.as_object().cloned().unwrap_or_default();
    spawn_run(
        &app,
        &state,
        tools,
        RunRequest {
            run_id,
            flow_id: source.flow_id.clone(),
            flow,
            inputs,
            replay_of: Some(source.id),
        },
    )
    .await
}

/// Cancels a run in progress; returns whether it was still running.
#[tauri::command]
pub fn flow_run_cancel(state: State<'_, AppState>, run_id: String) -> bool {
    match state.running_flows.lock().unwrap().get(&run_id) {
        Some(token) => {
            token.cancel();
            true
        }
        None => false,
    }
}

#[tauri::command]
pub async fn flow_run_get(state: State<'_, AppState>, run_id: String) -> CommandResult<FlowRun> {
    Ok(state.flow_runs.get(&run_id).await?)
}

/// The newest runs, optionally of one flow.
#[tauri::command]
pub async fn flow_run_list(
    state: State<'_, AppState>,
    flow_id: Option<String>,
    limit: Option<u32>,
) -> CommandResult<Vec<RunSummary>> {
    Ok(state
        .flow_runs
        .list(flow_id.as_deref(), limit.unwrap_or(50))
        .await?)
}

#[tauri::command]
pub async fn flow_run_delete(state: State<'_, AppState>, run_id: String) -> CommandResult<()> {
    Ok(state.flow_runs.delete(&run_id).await?)
}

/// Answers a question of a run (`flow://confirm`). Returns whether it was still waiting.
#[tauri::command]
pub fn flow_confirm(state: State<'_, AppState>, id: String, decision: Decision) -> bool {
    state.confirmations.answer(&id, decision)
}

/// The tools and servers that may run without asking.
#[tauri::command]
pub async fn tool_policy_get(state: State<'_, AppState>) -> CommandResult<ToolPolicy> {
    Ok(flow_run::load_policy(&state.settings).await?)
}

#[tauri::command]
pub async fn tool_policy_set(
    state: State<'_, AppState>,
    policy: ToolPolicy,
) -> CommandResult<ToolPolicy> {
    Ok(flow_run::save_policy(&state.settings, policy).await?)
}

/// Checks a flow (it does not have to be saved) against the servers that are connected right now.
/// Servers that are not connected are not connected for this: they are reported as unchecked.
#[tauri::command]
pub async fn flow_validate(
    state: State<'_, AppState>,
    flow: Flow,
) -> CommandResult<FlowValidation> {
    let servers = state.registry.list().await?;
    let mut catalog = ToolCatalog::new();
    for name in flow::referenced_servers(&flow) {
        let Some(server) = servers.iter().find(|s| s.input.name == name) else {
            // A server that does not exist is reported by validation itself.
            catalog.insert(name, Vec::new());
            continue;
        };
        if let Ok(tools) = state.sessions.list_tools(&server.id).await {
            catalog.insert(name, tools);
        }
    }
    Ok(flow::validate_available(&flow, &catalog))
}

/// Asks a model to write a flow for a goal, using the tools of the chosen servers (they are
/// connected on demand). The goal and the tool definitions are sent to the model's provider; one
/// call, or two when the first answer needs a repair. Nothing is saved or run here: the caller
/// saves and opens the flow only when the result has no issues.
#[tauri::command]
pub async fn flow_generate(
    state: State<'_, AppState>,
    goal: String,
    model: String,
    server_ids: Vec<String>,
    environment_id: Option<String>,
) -> CommandResult<GeneratedFlow> {
    let mut catalog = ToolCatalog::new();
    for id in &server_ids {
        let server = state.registry.get(id).await?;
        let tools = suite_tools(&state, id, environment_id.as_deref()).await?;
        catalog.insert(server.input.name, tools);
    }
    let settings = mcp_studio_llm::load_settings(&state.settings).await?;
    let (provider, model_name) = resolve_model(&settings, &state, &model)?;
    Ok(flow_gen::generate_flow(provider.as_ref(), &model_name, &goal, &catalog).await?)
}

/// The YAML text of a flow, for the editor's YAML view.
#[tauri::command]
pub fn flow_to_yaml(flow: Flow) -> CommandResult<String> {
    Ok(flow_yaml::to_yaml(&flow)?)
}

/// Parses YAML text into a flow, for the editor's YAML view.
#[tauri::command]
pub fn flow_from_yaml(yaml: String) -> CommandResult<Flow> {
    Ok(flow_yaml::from_yaml(&yaml)?)
}

/// Markdown documentation of a server's tools: purpose and parameters from the definitions you pass,
/// examples and error cases from the recorded history of that server. Nothing is sent anywhere.
async fn render_server_docs(
    state: &AppState,
    server_id: &str,
    tools: &[ToolInfo],
) -> CommandResult<String> {
    let server = state.registry.get(server_id).await?;
    let history = state
        .sessions
        .history()
        .list(&HistoryFilter {
            server_id: Some(server_id.to_owned()),
            limit: Some(1000),
            ..HistoryFilter::default()
        })
        .await?;
    let generated_on = docs_gen::civil_date(mcp_studio_core::db::now_ms());
    Ok(docs_gen::render_docs(&DocsInput {
        server_name: &server.input.name,
        generated_on: &generated_on,
        tools,
        history: &history,
    }))
}

#[tauri::command]
pub async fn server_docs(
    state: State<'_, AppState>,
    server_id: String,
    tools: Vec<ToolInfo>,
) -> CommandResult<String> {
    render_server_docs(&state, &server_id, &tools).await
}

/// Writes the documentation of a server's tools to a Markdown file.
#[tauri::command]
pub async fn server_docs_export(
    state: State<'_, AppState>,
    server_id: String,
    tools: Vec<ToolInfo>,
    path: String,
) -> CommandResult<()> {
    let markdown = render_server_docs(&state, &server_id, &tools).await?;
    std::fs::write(&path, markdown)
        .map_err(|e| CommandError(format!("could not write {path}: {e}")))
}

#[tauri::command]
pub async fn test_suite_list(
    state: State<'_, AppState>,
    server_id: String,
) -> CommandResult<Vec<TestSuite>> {
    Ok(state.test_suites.list(&server_id).await?)
}

/// Creates a suite (`id` is null) or replaces an existing one with all its cases.
#[tauri::command]
pub async fn test_suite_save(
    state: State<'_, AppState>,
    id: Option<String>,
    input: TestSuiteInput,
) -> CommandResult<TestSuite> {
    Ok(state.test_suites.save(id.as_deref(), input).await?)
}

#[tauri::command]
pub async fn test_suite_delete(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.test_suites.delete(&id).await?)
}

/// Writes a test suite as a YAML file.
#[tauri::command]
pub async fn test_suite_export(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> CommandResult<()> {
    let yaml = state.test_suites.export_yaml(&id).await?;
    std::fs::write(&path, yaml).map_err(|e| CommandError(format!("could not write {path}: {e}")))
}

/// Adds the test suite in a YAML file to the server the file names.
#[tauri::command]
pub async fn test_suite_import(
    state: State<'_, AppState>,
    path: String,
) -> CommandResult<TestSuite> {
    let yaml = std::fs::read_to_string(&path)
        .map_err(|e| CommandError(format!("could not read {path}: {e}")))?;
    Ok(state.test_suites.import_yaml(&yaml).await?)
}

/// The tools of the server of a suite, connecting the server when needed.
async fn suite_tools(
    state: &AppState,
    server_id: &str,
    environment_id: Option<&str>,
) -> CommandResult<Vec<ToolInfo>> {
    state.sessions.connect(server_id, environment_id).await?;
    Ok(state.sessions.list_tools(server_id).await?)
}

fn resolve_model(
    settings: &mcp_studio_core::llm::ProviderSettings,
    state: &AppState,
    model: &str,
) -> CommandResult<(Arc<dyn mcp_studio_core::llm::LlmProvider>, String)> {
    let resolved = mcp_studio_llm::resolve(settings, state.secrets.as_ref(), model)
        .map_err(|e| CommandError(e.message))?;
    Ok((resolved.provider, resolved.model))
}

/// Asks a model for variants of the prompt and tool descriptions of a suite. `failing` are the
/// cases that the current descriptions get wrong (from a baseline run), so the model can aim at
/// them. This sends the tool definitions and those cases to the model's provider: one call.
#[tauri::command]
pub async fn variants_propose(
    state: State<'_, AppState>,
    suite_id: String,
    model: String,
    count: u32,
    failing: Vec<compare::CaseResult>,
    environment_id: Option<String>,
) -> CommandResult<Vec<Variant>> {
    let suite = state.test_suites.get(&suite_id).await?;
    let tools = suite_tools(&state, &suite.server_id, environment_id.as_deref()).await?;
    let settings = mcp_studio_llm::load_settings(&state.settings).await?;
    let (provider, model_name) = resolve_model(&settings, &state, &model)?;
    Ok(compare::propose_variants(
        provider.as_ref(),
        &model_name,
        &tools,
        &suite,
        &failing,
        count.clamp(1, 6) as usize,
    )
    .await?)
}

/// Runs a suite with each variant in the background. Progress arrives as `eval://event` events.
/// Every case of every variant is one call to the model's provider; the tools are only offered to
/// the model and never called. The caller chooses `run_id` so it can listen before the start.
#[tauri::command]
pub async fn variants_run(
    app: AppHandle,
    state: State<'_, AppState>,
    run_id: String,
    suite_id: String,
    model: String,
    variants: Vec<Variant>,
    environment_id: Option<String>,
) -> CommandResult<()> {
    if state.running_flows.lock().unwrap().contains_key(&run_id) {
        return Err(CommandError("this comparison is already going".into()));
    }
    let suite = state.test_suites.get(&suite_id).await?;
    let tools = suite_tools(&state, &suite.server_id, environment_id.as_deref()).await?;
    let settings = mcp_studio_llm::load_settings(&state.settings).await?;
    let (provider, model_name) = resolve_model(&settings, &state, &model)?;
    let cancel = tokio_util::sync::CancellationToken::new();
    state
        .running_flows
        .lock()
        .unwrap()
        .insert(run_id.clone(), cancel.clone());
    tauri::async_runtime::spawn(async move {
        for variant in &variants {
            if cancel.is_cancelled() {
                break;
            }
            let on_case = |result: &compare::CaseResult| {
                let _ = app.emit(
                    "eval://event",
                    EvalEvent::CaseDone {
                        run_id: run_id.clone(),
                        variant_id: variant.id.clone(),
                        case_id: result.case_id.clone(),
                        passed: result.passed,
                    },
                );
            };
            let result = compare::evaluate_variant(
                provider.as_ref(),
                &model_name,
                &tools,
                &suite,
                variant,
                &cancel,
                &on_case,
            )
            .await;
            let _ = app.emit(
                "eval://event",
                EvalEvent::VariantDone {
                    run_id: run_id.clone(),
                    result,
                },
            );
        }
        let _ = app.emit(
            "eval://event",
            EvalEvent::Finished {
                run_id: run_id.clone(),
                cancelled: cancel.is_cancelled(),
                error: None,
            },
        );
        if let Some(state) = app.try_state::<AppState>() {
            state.running_flows.lock().unwrap().remove(&run_id);
        }
    });
    Ok(())
}

/// Checks tool definitions for vague descriptions, missing `required` fields, overlapping tools and
/// oversized definitions, the recorded history of the server for results without a declared output
/// schema, and the stored definitions of the other servers for tools of the same name. Nothing is sent
/// anywhere.
#[tauri::command]
pub async fn tools_lint(
    state: State<'_, AppState>,
    server_id: String,
    tools: Vec<ToolInfo>,
) -> CommandResult<LintReport> {
    let sessions = &state.sessions;
    Ok(lint::lint_server(
        sessions.history(),
        sessions.tool_definitions(),
        &server_id,
        &tools,
    )
    .await?)
}

#[tauri::command]
pub async fn price_list(state: State<'_, AppState>) -> CommandResult<Vec<Price>> {
    Ok(state.prices.list().await?)
}

#[tauri::command]
pub async fn price_set(state: State<'_, AppState>, price: Price) -> CommandResult<Price> {
    Ok(state.prices.set(price).await?)
}

#[tauri::command]
pub async fn price_remove(state: State<'_, AppState>, model: String) -> CommandResult<()> {
    Ok(state.prices.delete(&model).await?)
}

/// Tokens (and, with a price model, the cost of one request) of a server's tool definitions. Pure
/// computation on the given tools; nothing is sent to the server.
#[tauri::command]
pub async fn tools_context_cost(
    state: State<'_, AppState>,
    tools: Vec<ToolInfo>,
    model: Option<String>,
) -> CommandResult<ContextCost> {
    let price = match model {
        Some(model) => state.prices.get(&model).await.ok(),
        None => None,
    };
    Ok(metering::context_cost(&tools, price.as_ref()))
}

/// Tokens and cost of the tool calls of one session.
#[tauri::command]
pub async fn session_usage(
    state: State<'_, AppState>,
    session_id: String,
    model: Option<String>,
) -> CommandResult<SessionUsage> {
    let price = match model {
        Some(model) => state.prices.get(&model).await.ok(),
        None => None,
    };
    Ok(metering::session_usage(&state.db, &session_id, price.as_ref()).await?)
}

#[tauri::command]
pub async fn server_list(state: State<'_, AppState>) -> CommandResult<Vec<ServerDefinition>> {
    Ok(state.registry.list().await?)
}

#[tauri::command]
pub async fn server_get(state: State<'_, AppState>, id: String) -> CommandResult<ServerDefinition> {
    Ok(state.registry.get(&id).await?)
}

#[tauri::command]
pub async fn server_add(
    state: State<'_, AppState>,
    input: ServerInput,
) -> CommandResult<ServerDefinition> {
    Ok(state.registry.create(input).await?)
}

#[tauri::command]
pub async fn server_update(
    state: State<'_, AppState>,
    id: String,
    input: ServerInput,
) -> CommandResult<ServerDefinition> {
    let previous = state.registry.get(&id).await?;
    let updated = state.registry.update(&id, input).await?;
    state.sessions.roots_changed(&id).await?;
    // Drop secrets the edited definition no longer references.
    let still_used = references_in(&updated.input);
    for name in references_in(&previous.input) {
        if !still_used.contains(&name) {
            state.secrets.delete(&name)?;
        }
    }
    Ok(updated)
}

/// The questions of servers (sampling, elicitation) that wait for the user, optionally of one server.
#[tauri::command]
pub fn client_requests_pending(
    state: State<'_, AppState>,
    server_id: Option<String>,
) -> Vec<ClientRequest> {
    state.sessions.requests().pending(server_id.as_deref())
}

/// Gives the answer of the user to a question of a server.
#[tauri::command]
pub fn client_request_answer(
    state: State<'_, AppState>,
    id: String,
    answer: ClientAnswer,
) -> CommandResult<()> {
    Ok(state.sessions.requests().answer(&id, answer)?)
}

/// Lets a model write an answer to a sampling request. This sends the messages of the request to
/// the provider of `model`, so it only runs when the user asks for it. The answer is only a
/// suggestion: nothing reaches the server until the user sends it.
#[tauri::command]
pub async fn client_request_suggest(
    state: State<'_, AppState>,
    id: String,
    model: String,
) -> CommandResult<SamplingSuggestion> {
    let request = state
        .sessions
        .requests()
        .get(&id)
        .ok_or_else(|| CommandError("the request is no longer waiting".into()))?;
    let settings = mcp_studio_llm::load_settings(&state.settings).await?;
    let (provider, model) = resolve_model(&settings, &state, &model)?;
    let completion = provider
        .complete(&client_requests::sampling_to_completion(
            &request.params.0,
            &model,
        )?)
        .await
        .map_err(|e| CommandError(e.message))?;
    Ok(SamplingSuggestion {
        text: completion.text(),
        model: completion.model,
    })
}

/// The servers whose tool definitions changed and that the user has not seen.
#[tauri::command]
pub async fn tool_definition_changes(
    state: State<'_, AppState>,
) -> CommandResult<Vec<DefinitionChanges>> {
    Ok(state.sessions.tool_definitions().changes().await?)
}

/// Stores the shown definitions as seen.
#[tauri::command]
pub async fn tool_definitions_seen(
    state: State<'_, AppState>,
    id: String,
    shown: String,
) -> CommandResult<()> {
    Ok(state
        .sessions
        .tool_definitions()
        .mark_seen(&id, &shown)
        .await?)
}

#[tauri::command]
pub async fn server_remove(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    let existing = state.registry.get(&id).await?;
    state.registry.delete(&id).await?;
    for name in references_in(&existing.input) {
        state.secrets.delete(&name)?;
    }
    state.secrets.delete(&oauth::credential_key(&id))?;
    Ok(())
}

/// Stores a secret value in the OS keyring under `name` (the part after `keyring:`).
#[tauri::command]
pub fn secret_set(state: State<'_, AppState>, name: String, value: String) -> CommandResult<()> {
    if secrets::reference_name(&secrets::reference(&name)).is_none() {
        return Err(CommandError("secret name must not be empty".into()));
    }
    Ok(state.secrets.set(&name, &value)?)
}

#[tauri::command]
pub fn secret_delete(state: State<'_, AppState>, name: String) -> CommandResult<()> {
    Ok(state.secrets.delete(&name)?)
}

#[tauri::command]
pub async fn environment_list(state: State<'_, AppState>) -> CommandResult<Vec<Environment>> {
    Ok(state.environments.list().await?)
}

#[tauri::command]
pub async fn environment_add(
    state: State<'_, AppState>,
    input: EnvironmentInput,
) -> CommandResult<Environment> {
    Ok(state.environments.create(input).await?)
}

#[tauri::command]
pub async fn environment_update(
    state: State<'_, AppState>,
    id: String,
    input: EnvironmentInput,
) -> CommandResult<Environment> {
    let previous = state.environments.get(&id).await?;
    let updated = state.environments.update(&id, input).await?;
    let still_used = secret_names(&updated.input);
    for name in secret_names(&previous.input) {
        if !still_used.contains(&name) {
            state.secrets.delete(&name)?;
        }
    }
    Ok(updated)
}

#[tauri::command]
pub async fn environment_remove(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    let existing = state.environments.get(&id).await?;
    state.environments.delete(&id).await?;
    for name in secret_names(&existing.input) {
        state.secrets.delete(&name)?;
    }
    Ok(())
}

fn secret_names(input: &EnvironmentInput) -> Vec<String> {
    input
        .variables
        .values()
        .filter_map(|v| secrets::reference_name(v).map(str::to_owned))
        .collect()
}

#[tauri::command]
pub async fn messages_query(
    state: State<'_, AppState>,
    filter: MessageFilter,
) -> CommandResult<Vec<MessageRecord>> {
    Ok(query_messages(&state.db, &filter).await?)
}

/// Checks a recorded `tools/call` response against the `outputSchema` listed in its session.
#[tauri::command]
pub async fn message_output_check(
    state: State<'_, AppState>,
    message_id: u32,
) -> CommandResult<ResponseCheck> {
    Ok(check_response(&state.db, &state.schemas, i64::from(message_id)).await?)
}

#[tauri::command]
pub async fn session_list(
    state: State<'_, AppState>,
    server_id: Option<String>,
) -> CommandResult<Vec<SessionSummary>> {
    Ok(session_file::sessions(&state.db, server_id.as_deref()).await?)
}

#[tauri::command]
pub async fn mock_list(state: State<'_, AppState>) -> CommandResult<Vec<Mock>> {
    Ok(state.http_proxy.mocks().await?)
}

/// Copies the answered requests of a session into a new mock.
#[tauri::command]
pub async fn mock_create(
    state: State<'_, AppState>,
    session_id: String,
    name: String,
) -> CommandResult<Mock> {
    let mut created = mock::create(&state.db, &session_id, &name).await?;
    created.url = state.http_proxy.mock_url(&created.name);
    Ok(created)
}

/// Changes the options of a mock, also for the clients that are connected to it.
#[tauri::command]
pub async fn mock_set_options(
    state: State<'_, AppState>,
    id: String,
    options: MockOptions,
) -> CommandResult<()> {
    Ok(mock::set_options(&state.db, &id, options).await?)
}

#[tauri::command]
pub async fn mock_remove(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(mock::remove(&state.db, &id).await?)
}

/// Writes a mock as a file with secrets masked.
#[tauri::command]
pub async fn mock_export(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> CommandResult<()> {
    Ok(mock::export(&state.db, &id, std::path::Path::new(&path)).await?)
}

/// Stores the mock of a file as a new one, under a free name.
#[tauri::command]
pub async fn mock_import(state: State<'_, AppState>, path: String) -> CommandResult<Mock> {
    let mut imported = mock::import(&state.db, std::path::Path::new(&path)).await?;
    imported.url = state.http_proxy.mock_url(&imported.name);
    Ok(imported)
}

/// The recorded entries of a mock without their payloads.
#[tauri::command]
pub async fn mock_entries(
    state: State<'_, AppState>,
    mock_id: String,
) -> CommandResult<Vec<MockEntry>> {
    Ok(mock::entries::list(&state.db, &mock_id).await?)
}

#[tauri::command]
pub async fn mock_entry_read(
    state: State<'_, AppState>,
    mock_id: String,
    position: i64,
) -> CommandResult<MockPayloads> {
    Ok(mock::entries::read(&state.db, &mock_id, position).await?)
}

/// Replaces request and response of an entry, also for the clients that are connected.
#[tauri::command]
pub async fn mock_entry_save(
    state: State<'_, AppState>,
    mock_id: String,
    position: i64,
    payloads: MockPayloads,
) -> CommandResult<()> {
    Ok(mock::entries::save(&state.db, &mock_id, position, &payloads).await?)
}

#[tauri::command]
pub async fn mock_entry_remove(
    state: State<'_, AppState>,
    mock_id: String,
    position: i64,
) -> CommandResult<()> {
    Ok(mock::entries::remove(&state.db, &mock_id, position).await?)
}

/// Stores the session of a file as a new, imported session.
#[tauri::command]
pub async fn session_import(
    state: State<'_, AppState>,
    path: String,
) -> CommandResult<SessionSummary> {
    Ok(session_file::import(&state.db, std::path::Path::new(&path)).await?)
}

/// Removes one imported session and its messages.
#[tauri::command]
pub async fn session_remove(state: State<'_, AppState>, session_id: String) -> CommandResult<()> {
    Ok(session_file::remove_imported(&state.db, &session_id).await?)
}

/// The patterns and paths of the last export.
#[tauri::command]
pub async fn session_export_rules(state: State<'_, AppState>) -> CommandResult<MaskingRules> {
    Ok(session_file::remembered_rules(&state.db).await?)
}

/// What exporting a session would mask. Writes nothing.
#[tauri::command]
pub async fn session_export_preview(
    state: State<'_, AppState>,
    session_id: String,
    rules: MaskingRules,
) -> CommandResult<SessionExportPreview> {
    Ok(session_file::preview(&state.db, state.secrets.as_ref(), &session_id, &rules).await?)
}

/// Writes one session as a file with secrets and the matches of `rules` masked, up to the message
/// the preview ended with.
#[tauri::command]
pub async fn session_export(
    state: State<'_, AppState>,
    session_id: String,
    last_message_id: i64,
    path: String,
    rules: MaskingRules,
) -> CommandResult<MaskedCounts> {
    Ok(session_file::export(
        &state.db,
        state.secrets.as_ref(),
        &session_id,
        Some(last_message_id),
        std::path::Path::new(&path),
        &rules,
    )
    .await?)
}

#[tauri::command]
pub async fn server_connect(
    state: State<'_, AppState>,
    id: String,
    environment_id: Option<String>,
) -> CommandResult<()> {
    state
        .sessions
        .connect(&id, environment_id.as_deref())
        .await?;
    Ok(())
}

#[tauri::command]
pub async fn server_disconnect(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.sessions.disconnect(&id).await?)
}

/// Buffered log lines (stderr and MCP log notifications) of a server.
#[tauri::command]
pub fn server_logs(state: State<'_, AppState>, id: String) -> Vec<LogEvent> {
    state.sessions.logs(&id)
}

#[tauri::command]
pub fn server_details(state: State<'_, AppState>, id: String) -> CommandResult<ServerDetails> {
    Ok(state.sessions.details(&id)?)
}

#[tauri::command]
pub async fn tools_list(state: State<'_, AppState>, id: String) -> CommandResult<Vec<ToolInfo>> {
    Ok(state.sessions.list_tools(&id).await?)
}

#[tauri::command]
pub async fn resources_list(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<Vec<ResourceInfo>> {
    Ok(explorer::list_resources(&state.sessions.peer(&id)?).await?)
}

#[tauri::command]
pub async fn resource_templates_list(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<Vec<ResourceTemplateInfo>> {
    Ok(explorer::list_resource_templates(&state.sessions.peer(&id)?).await?)
}

#[tauri::command]
pub async fn prompts_list(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<Vec<PromptInfo>> {
    Ok(explorer::list_prompts(&state.sessions.peer(&id)?).await?)
}

/// The saved requests that can become calls of a baseline of the server.
#[tauri::command]
pub async fn baseline_call_offers(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<Vec<CallOffer>> {
    let runner = call_runner(&state, &id, None);
    Ok(runner.offers(&state.collections).await?)
}

/// Writes the definitions of a connected server to a baseline file, after running the selected
/// requests for their responses.
#[tauri::command]
pub async fn baseline_save(
    state: State<'_, AppState>,
    id: String,
    path: String,
    calls: Vec<SaveCall>,
    ignore: Vec<String>,
    environment_id: Option<String>,
) -> CommandResult<SaveReport> {
    let runner = call_runner(&state, &id, environment_id.as_deref());
    let baseline = runner.baseline(&state.collections, &calls, ignore).await?;
    baseline.write(path.as_ref())?;
    Ok(SaveReport {
        calls: baseline.calls.len() as u32,
        failed: baseline.calls.iter().filter(|c| c.failed).count() as u32,
    })
}

/// The calls of the baseline file at `path`, for the user to confirm.
#[tauri::command]
pub async fn baseline_calls(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> CommandResult<CallPlan> {
    let before = Baseline::read(path.as_ref())?;
    let tools = if before.calls.is_empty() {
        vec![]
    } else {
        state.sessions.list_tools(&id).await?
    };
    Ok(calls::plan(&before, &tools)?)
}

/// Compares a connected server with the baseline file at `path`; of its calls, only the confirmed
/// ones run. A refused file is reported before the server is asked for anything.
#[tauri::command]
pub async fn baseline_compare(
    state: State<'_, AppState>,
    id: String,
    path: String,
    confirmed: Option<ConfirmedCalls>,
    environment_id: Option<String>,
) -> CommandResult<BaselineComparison> {
    let before = Baseline::read(path.as_ref())?;
    let runner = call_runner(&state, &id, environment_id.as_deref());
    Ok(BaselineComparison::run(&runner, before, confirmed.as_ref()).await?)
}

fn call_runner<'a>(
    state: &'a AppState,
    server_id: &'a str,
    environment_id: Option<&'a str>,
) -> CallRunner<'a> {
    CallRunner {
        sessions: &state.sessions,
        server_id,
        environment_id,
        timeout: calls::CALL_TIMEOUT,
    }
}

#[tauri::command]
pub async fn tool_call(
    state: State<'_, AppState>,
    request: ToolCallRequest,
) -> CommandResult<ToolCallResult> {
    Ok(state.sessions.call_tool(request).await?)
}

/// Cancels a running tool call; returns whether a call with this id was still running.
#[tauri::command]
pub fn request_cancel(state: State<'_, AppState>, call_id: String) -> bool {
    state.sessions.cancel_call(&call_id)
}

#[tauri::command]
pub async fn resource_read(
    state: State<'_, AppState>,
    id: String,
    uri: String,
) -> CommandResult<JsonValue> {
    Ok(state.sessions.read_resource(&id, &uri).await?)
}

#[tauri::command]
pub async fn prompt_get(
    state: State<'_, AppState>,
    id: String,
    name: String,
    arguments: BTreeMap<String, String>,
) -> CommandResult<JsonValue> {
    Ok(state.sessions.get_prompt(&id, &name, &arguments).await?)
}

/// What is set up in the live session of a server: watched resources and the log level.
#[tauri::command]
pub fn session_state(state: State<'_, AppState>, id: String) -> SessionState {
    state.sessions.session_state(&id)
}

#[tauri::command]
pub async fn resource_subscribe(
    state: State<'_, AppState>,
    id: String,
    uri: String,
) -> CommandResult<()> {
    Ok(state.sessions.subscribe_resource(&id, &uri).await?)
}

#[tauri::command]
pub async fn resource_unsubscribe(
    state: State<'_, AppState>,
    id: String,
    uri: String,
) -> CommandResult<()> {
    Ok(state.sessions.unsubscribe_resource(&id, &uri).await?)
}

#[tauri::command]
pub async fn server_set_log_level(
    state: State<'_, AppState>,
    id: String,
    level: String,
) -> CommandResult<()> {
    Ok(state.sessions.set_log_level(&id, &level).await?)
}

/// Suggestions of the server for a partly typed prompt argument or template variable.
#[tauri::command]
pub async fn completion_complete(
    state: State<'_, AppState>,
    id: String,
    target: CompletionTarget,
    argument: String,
    value: String,
    context: BTreeMap<String, String>,
) -> CommandResult<Completions> {
    Ok(explorer::complete(
        &state.sessions.peer(&id)?,
        &target,
        &argument,
        &value,
        &context,
    )
    .await?)
}

#[tauri::command]
pub async fn collections_tree(state: State<'_, AppState>) -> CommandResult<CollectionTree> {
    Ok(state.collections.tree().await?)
}

#[tauri::command]
pub async fn collection_create(
    state: State<'_, AppState>,
    parent_id: Option<String>,
    name: String,
) -> CommandResult<CollectionNode> {
    Ok(state
        .collections
        .create_collection(parent_id.as_deref(), &name)
        .await?)
}

#[tauri::command]
pub async fn collection_rename(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> CommandResult<()> {
    Ok(state.collections.rename_collection(&id, &name).await?)
}

#[tauri::command]
pub async fn collection_move(
    state: State<'_, AppState>,
    id: String,
    parent_id: Option<String>,
) -> CommandResult<()> {
    Ok(state
        .collections
        .move_collection(&id, parent_id.as_deref())
        .await?)
}

#[tauri::command]
pub async fn collection_delete(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.collections.delete_collection(&id).await?)
}

#[tauri::command]
pub async fn request_save(
    state: State<'_, AppState>,
    input: SavedRequestInput,
) -> CommandResult<SavedRequest> {
    Ok(state.collections.save_request(input).await?)
}

#[tauri::command]
pub async fn request_update(
    state: State<'_, AppState>,
    id: String,
    input: SavedRequestInput,
) -> CommandResult<()> {
    Ok(state.collections.update_request(&id, input).await?)
}

#[tauri::command]
pub async fn request_delete(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.collections.delete_request(&id).await?)
}

/// Writes a collection (folder with subfolders and requests) to a JSON file.
#[tauri::command]
pub async fn collection_export(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> CommandResult<()> {
    let json = state.collections.export_collection(&id).await?;
    std::fs::write(&path, json).map_err(|e| CommandError(format!("could not write {path}: {e}")))
}

/// Imports a collection file under `parent_id` (or at the top level).
#[tauri::command]
pub async fn collection_import(
    state: State<'_, AppState>,
    path: String,
    parent_id: Option<String>,
) -> CommandResult<ImportReport> {
    let json = std::fs::read_to_string(&path)
        .map_err(|e| CommandError(format!("could not read {path}: {e}")))?;
    Ok(state
        .collections
        .import_collection(&json, parent_id.as_deref())
        .await?)
}

#[tauri::command]
pub async fn history_list(
    state: State<'_, AppState>,
    filter: HistoryFilter,
) -> CommandResult<Vec<HistoryEntry>> {
    Ok(state.sessions.history().list(&filter).await?)
}

/// Deletes the history of one server, or of all servers. Returns how many entries were removed.
#[tauri::command]
pub async fn history_clear(
    state: State<'_, AppState>,
    server_id: Option<String>,
) -> CommandResult<u64> {
    Ok(state.sessions.history().clear(server_id.as_deref()).await?)
}

/// Runs `az login` so the user can sign in to Azure in the browser. Returns when the CLI is done.
#[tauri::command]
pub async fn azure_login(tenant: Option<String>) -> CommandResult<()> {
    Ok(mcp_studio_core::azure_auth::login(tenant.as_deref()).await?)
}

/// Absolute path of the reference server that ships with the app, if it was found.
#[tauri::command]
pub fn demo_server_path() -> Option<String> {
    mcp_studio_core::proxy::locate_demo_server().map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn proxy_info(state: State<'_, AppState>) -> ProxyInfo {
    state
        .proxy
        .info(&state.discovery_file, state.http_proxy.port())
}

/// The environment whose variables apply to sessions started through the proxy.
#[tauri::command]
pub fn proxy_set_environment(state: State<'_, AppState>, id: Option<String>) {
    state.proxy.set_environment(id.clone());
    state.http_proxy.set_environment(id);
}

/// Signs in to an OAuth-protected server in the browser. Returns when the tokens are stored.
#[tauri::command]
pub async fn oauth_sign_in(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<()> {
    let opener = crate::sink::BrowserOpener { app };
    Ok(state.sessions.sign_in(&id, &opener).await?)
}

#[tauri::command]
pub async fn oauth_sign_out(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    Ok(state.sessions.sign_out(&id).await?)
}

#[tauri::command]
pub async fn oauth_status(state: State<'_, AppState>, id: String) -> CommandResult<bool> {
    Ok(state.sessions.is_signed_in(&id).await)
}

/// Well-known client configuration files of the current user.
#[tauri::command]
pub fn import_sources(app: AppHandle) -> Vec<ConfigSource> {
    let home = app.path().home_dir().ok();
    let app_data = app.path().data_dir().ok();
    client_formats::detect_sources(home.as_deref(), app_data.as_deref())
        .into_iter()
        .map(|s| ConfigSource {
            label: s.label,
            path: s.path,
            exists: s.exists,
        })
        .collect()
}

/// Everything the routing of client entries needs from the running app.
fn route_context<'a>(app: &AppHandle, state: &'a AppState) -> CommandResult<RouteContext<'a>> {
    let backup_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| CommandError(e.to_string()))?
        .join("client-backups");
    Ok(RouteContext {
        db: &state.db,
        registry: &state.registry,
        secrets: state.secrets.as_ref(),
        proxy_binary: mcp_studio_core::proxy::locate_proxy_binary(),
        http_proxy_port: state.http_proxy.port(),
        backup_dir,
    })
}

/// The configuration files of the clients that can be routed through MCP Studio. Only these files
/// are ever changed.
fn client_sources(app: &AppHandle) -> Vec<ClientSource> {
    let home = app.path().home_dir().ok();
    let app_data = app.path().data_dir().ok();
    client_formats::detect_sources(home.as_deref(), app_data.as_deref())
}

/// The servers of every detected client configuration file, and whether they go through MCP Studio.
#[tauri::command]
pub async fn client_entries(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<ClientEntries> {
    let sources = client_sources(&app);
    Ok(client_routes::list_entries(&route_context(&app, &state)?, &sources).await?)
}

/// What routing an entry through MCP Studio would change. Changes nothing.
#[tauri::command]
pub async fn client_route_preview(
    app: AppHandle,
    state: State<'_, AppState>,
    target: EntryRef,
) -> CommandResult<RoutePreview> {
    let sources = client_sources(&app);
    Ok(client_routes::preview(&route_context(&app, &state)?, &sources, &target).await?)
}

/// Points an entry of a client's configuration at the MCP Studio proxy, after a backup.
#[tauri::command]
pub async fn client_route(
    app: AppHandle,
    state: State<'_, AppState>,
    target: EntryRef,
) -> CommandResult<RouteResult> {
    let sources = client_sources(&app);
    Ok(client_routes::route(&route_context(&app, &state)?, &sources, &target).await?)
}

/// Puts the original entry back. Without `force`, an entry that was changed since is left alone.
#[tauri::command]
pub async fn client_unroute(
    state: State<'_, AppState>,
    route_id: String,
    force: bool,
) -> CommandResult<UnrouteResult> {
    Ok(client_routes::unroute(&state.db, &route_id, force).await?)
}

/// Lists the servers defined in a client configuration file.
#[tauri::command]
pub async fn import_preview(
    state: State<'_, AppState>,
    path: String,
) -> CommandResult<Vec<ImportCandidate>> {
    let json = std::fs::read_to_string(&path)
        .map_err(|e| CommandError(format!("could not read {path}: {e}")))?;
    let existing: Vec<ServerInput> = state
        .registry
        .list()
        .await?
        .into_iter()
        .map(|s| s.input)
        .collect();
    Ok(client_import::parse_config(&json, &existing)?)
}

#[tauri::command]
pub async fn import_apply(
    state: State<'_, AppState>,
    servers: Vec<ServerInput>,
) -> CommandResult<ImportSummary> {
    Ok(client_import::import_servers(&state.registry, state.secrets.as_ref(), servers).await)
}
