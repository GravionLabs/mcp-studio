import type { Signal } from "@angular/core";
import { Injectable, inject, signal } from "@angular/core";
import type {
  BaselineComparison,
  CallOffer,
  CallPlan,
  ConfirmedCalls,
  SaveCall,
  SaveReport,
  AppInfo,
  McpRegistryPage,
  CollectionNode,
  CollectionTree,
  ClientEntries,
  ConfigSource,
  EntryRef,
  ContextCost,
  ExportConfig,
  ExportStatus,
  Flow,
  FlowRecord,
  FlowValidation,
  FlowRun,
  CountingStatus,
  DefinitionChanges,
  Decision,
  HistoryEntry,
  HistoryFilter,
  ImportCandidate,
  ImportReport,
  ImportSummary,
  LintReport,
  SavedRequest,
  SavedRequestInput,
  Environment,
  EnvironmentInput,
  LogEvent,
  MessageFilter,
  Mock,
  MockEntry,
  MockOptions,
  MockPayloads,
  MessageRecord,
  ProxyInfo,
  ResponseCheck,
  RetentionPolicy,
  StorageInfo,
  WorkspaceChanges,
  RoutePreview,
  RouteResult,
  UnrouteResult,
  PromptInfo,
  Price,
  ProviderSettings,
  ProviderStatus,
  ProviderTestResult,
  RunSummary,
  ResourceInfo,
  ResourceTemplateInfo,
  ServerDefinition,
  ServerDetails,
  ServerInput,
  SessionUsage,
  Span,
  SpanFilter,
  ToolCallRequest,
  ToolCallResult,
  TestSuite,
  TestSuiteInput,
  ToolInfo,
  Variant,
  CaseResult,
  ClientAnswer,
  ClientRequest,
  CompletionTarget,
  Completions,
  MaskedCounts,
  SessionExportPreview,
  MaskingRules,
  SessionSummary,
  SessionState,
  SamplingSuggestion,
  GeneratedFlow,
  ToolPolicy,
  UpdateInfo,
} from "./bindings";
import { IpcError, describeError } from "./ipc-error";
import { IPC_INVOKE, IPC_LISTEN } from "./ipc.tokens";

/** Typed wrapper around Tauri commands and events. Every command has one method here. */
@Injectable({ providedIn: "root" })
export class TauriIpcService {
  private readonly invokeFn = inject(IPC_INVOKE);
  private readonly listenFn = inject(IPC_LISTEN);

  /** Calls a command and converts rejections into {@link IpcError}. */
  async call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
    try {
      return await this.invokeFn<T>(command, args);
    } catch (error) {
      throw new IpcError(command, describeError(error));
    }
  }

  /**
   * Exposes the latest payload of an event as a signal. The subscription lives as long as the
   * app; call the returned `stop` to unsubscribe earlier.
   */
  eventSignal<T>(event: string): { value: Signal<T | undefined>; stop: () => void } {
    const value = signal<T | undefined>(undefined);
    let unlisten: (() => void) | undefined;
    let stopped = false;
    void this.listenFn<T>(event, (payload) => value.set(payload)).then((fn) => {
      if (stopped) fn();
      else unlisten = fn;
    });
    return {
      value: value.asReadonly(),
      stop: () => {
        stopped = true;
        unlisten?.();
      },
    };
  }

  /** Subscribes to a Tauri event for the lifetime of the app (or until the returned function is called). */
  listen<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
    return this.listenFn<T>(event, handler);
  }

  appInfo(): Promise<AppInfo> {
    return this.call<AppInfo>("app_info");
  }

  /** The newest available version, or `null` when this one is current. */
  updateCheck(): Promise<UpdateInfo | null> {
    return this.call<UpdateInfo | null>("update_check");
  }

  /** Downloads and installs the update found by the last check; the app restarts afterwards. */
  updateInstall(): Promise<void> {
    return this.call("update_install");
  }

  spansQuery(filter: SpanFilter): Promise<Span[]> {
    return this.call("spans_query", { filter });
  }

  retentionGet(): Promise<RetentionPolicy> {
    return this.call("retention_get");
  }

  retentionSet(policy: RetentionPolicy): Promise<RetentionPolicy> {
    return this.call("retention_set", { policy });
  }

  storageInfo(): Promise<StorageInfo> {
    return this.call("storage_info");
  }

  historyDeleteAll(): Promise<number> {
    return this.call("history_delete_all");
  }

  workspaceExport(path: string): Promise<void> {
    return this.call("workspace_export", { path });
  }

  workspacePreview(path: string): Promise<WorkspaceChanges> {
    return this.call("workspace_preview", { path });
  }

  workspaceImport(path: string): Promise<WorkspaceChanges> {
    return this.call("workspace_import", { path });
  }

  traceExportConfig(): Promise<ExportConfig> {
    return this.call("trace_export_config");
  }

  traceExportSetConfig(config: ExportConfig): Promise<ExportConfig> {
    return this.call("trace_export_set_config", { config });
  }

  traceExportStatus(): Promise<ExportStatus> {
    return this.call("trace_export_status");
  }

  /** Sends the waiting spans now. */
  traceExportNow(): Promise<ExportStatus> {
    return this.call("trace_export_now");
  }

  tokenCountingStatus(): Promise<CountingStatus> {
    return this.call("token_counting_status");
  }

  tokenCountingSetModel(model: string): Promise<void> {
    return this.call("token_counting_set_model", { model });
  }

  /** What is set up in the live session of a server: watched resources and the log level. */
  sessionState(id: string): Promise<SessionState> {
    return this.call("session_state", { id });
  }

  resourceSubscribe(id: string, uri: string): Promise<void> {
    return this.call("resource_subscribe", { id, uri });
  }

  resourceUnsubscribe(id: string, uri: string): Promise<void> {
    return this.call("resource_unsubscribe", { id, uri });
  }

  serverSetLogLevel(id: string, level: string): Promise<void> {
    return this.call("server_set_log_level", { id, level });
  }

  /** Suggestions of the server for a partly typed prompt argument or template variable. */
  completionComplete(
    id: string,
    target: CompletionTarget,
    argument: string,
    value: string,
    context: Record<string, string>,
  ): Promise<Completions> {
    return this.call("completion_complete", { id, target, argument, value, context });
  }

  /** The questions of servers (sampling, elicitation) that wait for the user. */
  clientRequestsPending(serverId?: string): Promise<ClientRequest[]> {
    return this.call("client_requests_pending", { serverId });
  }

  clientRequestAnswer(id: string, answer: ClientAnswer): Promise<void> {
    return this.call("client_request_answer", { id, answer });
  }

  /** Lets a model draft an answer to a sampling request; sends the request's messages to it. */
  clientRequestSuggest(id: string, model: string): Promise<SamplingSuggestion> {
    return this.call("client_request_suggest", { id, model });
  }

  providerStatus(): Promise<ProviderStatus> {
    return this.call("provider_status");
  }

  providerSetSettings(settings: ProviderSettings): Promise<ProviderSettings> {
    return this.call("provider_set_settings", { settings });
  }

  /** Stores the API key of `anthropic` or `openai` in the OS keyring; `null` removes it. */
  providerSetKey(provider: "anthropic" | "openai", key: string | null): Promise<void> {
    return this.call("provider_set_key", { provider, key });
  }

  /** The models installed in the configured Ollama. */
  ollamaModels(): Promise<string[]> {
    return this.call("ollama_models");
  }

  /** Sends a tiny request to the provider of `model` (for example `ollama:llama3.1:8b`). */
  providerTest(model: string): Promise<ProviderTestResult> {
    return this.call("provider_test", { model });
  }

  /** Asks Anthropic for the exact token count of a message and saves it. */
  messageCountExact(messageId: number): Promise<number> {
    return this.call("message_count_exact", { messageId });
  }

  flowList(): Promise<FlowRecord[]> {
    return this.call("flow_list");
  }

  flowGet(id: string): Promise<FlowRecord> {
    return this.call("flow_get", { id });
  }

  /** Creates a flow (`id` null) or replaces an existing one. */
  flowSave(id: string | null, flow: Flow): Promise<FlowRecord> {
    return this.call("flow_save", { id, flow });
  }

  flowDelete(id: string): Promise<void> {
    return this.call("flow_delete", { id });
  }

  flowExport(id: string, path: string): Promise<void> {
    return this.call("flow_export", { id, path });
  }

  flowImport(path: string): Promise<FlowRecord> {
    return this.call("flow_import", { path });
  }

  /**
   * Starts a run in the background. Progress arrives as `flow://event` events and questions as
   * `flow://confirm`. The caller chooses `runId` so it can listen before the run begins. Pass `flow`
   * to run an unsaved flow, otherwise `flowId` is run.
   */
  flowRunStart(request: {
    runId: string;
    flowId: string | null;
    flow: Flow | null;
    inputs: Record<string, unknown>;
    environmentId: string | null;
  }): Promise<void> {
    return this.call("flow_run_start", request);
  }

  /**
   * Replays a run: tool calls are answered from what the run recorded, so no tool is called and
   * nothing needs confirmation; model calls run live. Progress arrives like for any run.
   */
  flowRunReplay(request: {
    runId: string;
    sourceRunId: string;
    useCurrentFlow: boolean;
    environmentId: string | null;
  }): Promise<void> {
    return this.call("flow_run_replay", request);
  }

  flowRunCancel(runId: string): Promise<boolean> {
    return this.call("flow_run_cancel", { runId });
  }

  flowRunGet(runId: string): Promise<FlowRun> {
    return this.call("flow_run_get", { runId });
  }

  flowRunList(flowId: string | null, limit: number | null = null): Promise<RunSummary[]> {
    return this.call("flow_run_list", { flowId, limit });
  }

  flowRunDelete(runId: string): Promise<void> {
    return this.call("flow_run_delete", { runId });
  }

  /** Answers a question of a run; returns whether it was still waiting. */
  flowConfirm(id: string, decision: Decision): Promise<boolean> {
    return this.call("flow_confirm", { id, decision });
  }

  toolPolicyGet(): Promise<ToolPolicy> {
    return this.call("tool_policy_get");
  }

  toolPolicySet(policy: ToolPolicy): Promise<ToolPolicy> {
    return this.call("tool_policy_set", { policy });
  }

  /** Checks a flow against the servers that are connected; the others are reported as unchecked. */
  flowValidate(flow: Flow): Promise<FlowValidation> {
    return this.call("flow_validate", { flow });
  }

  /**
   * Asks a model to write a flow for a goal using the tools of the chosen servers. Sends the goal
   * and the tool definitions to the model's provider. Nothing is saved or run.
   */
  flowGenerate(request: {
    goal: string;
    model: string;
    serverIds: string[];
    environmentId: string | null;
  }): Promise<GeneratedFlow> {
    return this.call("flow_generate", request);
  }

  flowToYaml(flow: Flow): Promise<string> {
    return this.call("flow_to_yaml", { flow });
  }

  flowFromYaml(yaml: string): Promise<Flow> {
    return this.call("flow_from_yaml", { yaml });
  }

  /** Markdown documentation of a server's tools, with examples and error cases from its history. */
  serverDocs(serverId: string, tools: ToolInfo[]): Promise<string> {
    return this.call("server_docs", { serverId, tools });
  }

  serverDocsExport(serverId: string, tools: ToolInfo[], path: string): Promise<void> {
    return this.call("server_docs_export", { serverId, tools, path });
  }

  testSuiteList(serverId: string): Promise<TestSuite[]> {
    return this.call("test_suite_list", { serverId });
  }

  /** Creates a suite (`id` null) or replaces an existing one with all its cases. */
  testSuiteSave(id: string | null, input: TestSuiteInput): Promise<TestSuite> {
    return this.call("test_suite_save", { id, input });
  }

  testSuiteDelete(id: string): Promise<void> {
    return this.call("test_suite_delete", { id });
  }

  testSuiteExport(id: string, path: string): Promise<void> {
    return this.call("test_suite_export", { id, path });
  }

  testSuiteImport(path: string): Promise<TestSuite> {
    return this.call("test_suite_import", { path });
  }

  /**
   * Asks a model for variants of the prompt and tool descriptions of a suite, aimed at the cases
   * that currently fail. Sends the tool definitions and those cases to the model's provider.
   */
  variantsPropose(request: {
    suiteId: string;
    model: string;
    count: number;
    failing: CaseResult[];
    environmentId: string | null;
  }): Promise<Variant[]> {
    return this.call("variants_propose", request);
  }

  /**
   * Runs a suite with each variant in the background; progress arrives as `eval://event`. Every
   * case of every variant is one call to the model's provider; tools are never called. Cancel it
   * with {@link flowRunCancel} (runs share the id space).
   */
  variantsRun(request: {
    runId: string;
    suiteId: string;
    model: string;
    variants: Variant[];
    environmentId: string | null;
  }): Promise<void> {
    return this.call("variants_run", request);
  }

  /**
   * Checks tool definitions for vague descriptions, missing `required` fields, overlap and size,
   * and the history of the server for results without a declared output schema.
   */
  toolsLint(serverId: string, tools: ToolInfo[]): Promise<LintReport> {
    return this.call("tools_lint", { serverId, tools });
  }

  priceList(): Promise<Price[]> {
    return this.call("price_list");
  }

  priceSet(price: Price): Promise<Price> {
    return this.call("price_set", { price });
  }

  priceRemove(model: string): Promise<void> {
    return this.call("price_remove", { model });
  }

  /** Tokens of the given tool definitions; with `model`, also the cost of sending them once. */
  toolsContextCost(tools: ToolInfo[], model: string | null): Promise<ContextCost> {
    return this.call("tools_context_cost", { tools, model });
  }

  /** The sessions of a server, or all of them with the imported ones; newest first. */
  sessionList(serverId: string | null): Promise<SessionSummary[]> {
    return this.call("session_list", { serverId });
  }

  /** One page of the MCP Registry: a request to the network. */
  mcpRegistryList(search: string | null, cursor: string | null): Promise<McpRegistryPage> {
    return this.call("mcp_registry_list", { search, cursor });
  }

  /** The address of the registry that is asked. */
  mcpRegistryAddress(): Promise<string> {
    return this.call("mcp_registry_address");
  }

  /** Stores that address, or the official one for an empty text. Sends no request. */
  mcpRegistrySetAddress(address: string): Promise<string> {
    return this.call("mcp_registry_set_address", { address });
  }

  /** Opens a repository link in the browser; the core refuses all but `https`. */
  mcpRegistryOpenLink(url: string): Promise<void> {
    return this.call("mcp_registry_open_link", { url });
  }

  mockList(): Promise<Mock[]> {
    return this.call("mock_list");
  }

  /** Copies the answered requests of a session into a new mock. */
  mockCreate(sessionId: string, name: string): Promise<Mock> {
    return this.call("mock_create", { sessionId, name });
  }

  /** The options apply to the next request, also of a client that is connected already. */
  mockSetOptions(id: string, options: MockOptions): Promise<void> {
    return this.call("mock_set_options", { id, options });
  }

  mockRemove(id: string): Promise<void> {
    return this.call("mock_remove", { id });
  }

  /** Writes the mock to a file, with secrets masked. */
  mockExport(id: string, path: string): Promise<void> {
    return this.call("mock_export", { id, path });
  }

  /** Stores the mock of a file as a new one, under a free name when its name is taken. */
  mockImport(path: string): Promise<Mock> {
    return this.call("mock_import", { path });
  }

  /** The recorded entries without their payloads; `mockEntryRead` gives those of one entry. */
  mockEntries(mockId: string): Promise<MockEntry[]> {
    return this.call("mock_entries", { mockId });
  }

  mockEntryRead(mockId: string, position: number): Promise<MockPayloads> {
    return this.call("mock_entry_read", { mockId, position });
  }

  /** Rejects with the reason when the texts are no JSON or the response is not complete. */
  mockEntrySave(mockId: string, position: number, payloads: MockPayloads): Promise<void> {
    return this.call("mock_entry_save", { mockId, position, payloads });
  }

  mockEntryRemove(mockId: string, position: number): Promise<void> {
    return this.call("mock_entry_remove", { mockId, position });
  }

  /** Stores the session of a file as a new, imported session. */
  sessionImport(path: string): Promise<SessionSummary> {
    return this.call("session_import", { path });
  }

  /** Removes one imported session and its messages. */
  sessionRemove(sessionId: string): Promise<void> {
    return this.call("session_remove", { sessionId });
  }

  /** The patterns and paths of the last export. */
  sessionExportRules(): Promise<MaskingRules> {
    return this.call("session_export_rules");
  }

  /** What exporting a session would mask. Writes nothing. */
  sessionExportPreview(sessionId: string, rules: MaskingRules): Promise<SessionExportPreview> {
    return this.call("session_export_preview", { sessionId, rules });
  }

  sessionExport(
    sessionId: string,
    lastMessageId: number,
    path: string,
    rules: MaskingRules,
  ): Promise<MaskedCounts> {
    return this.call("session_export", { sessionId, lastMessageId, path, rules });
  }

  sessionUsage(sessionId: string, model: string | null): Promise<SessionUsage> {
    return this.call("session_usage", { sessionId, model });
  }

  /** The servers whose tool definitions changed and that the user has not seen. */
  toolDefinitionChanges(): Promise<DefinitionChanges[]> {
    return this.call("tool_definition_changes");
  }

  /** `shown` is the field of the changes the user was looking at. */
  toolDefinitionsSeen(id: string, shown: string): Promise<void> {
    return this.call("tool_definitions_seen", { id, shown });
  }

  serverList(): Promise<ServerDefinition[]> {
    return this.call("server_list");
  }

  serverGet(id: string): Promise<ServerDefinition> {
    return this.call("server_get", { id });
  }

  serverAdd(input: ServerInput): Promise<ServerDefinition> {
    return this.call("server_add", { input });
  }

  serverUpdate(id: string, input: ServerInput): Promise<ServerDefinition> {
    return this.call("server_update", { id, input });
  }

  serverRemove(id: string): Promise<void> {
    return this.call("server_remove", { id });
  }

  secretSet(name: string, value: string): Promise<void> {
    return this.call("secret_set", { name, value });
  }

  secretDelete(name: string): Promise<void> {
    return this.call("secret_delete", { name });
  }

  environmentList(): Promise<Environment[]> {
    return this.call("environment_list");
  }

  environmentAdd(input: EnvironmentInput): Promise<Environment> {
    return this.call("environment_add", { input });
  }

  environmentUpdate(id: string, input: EnvironmentInput): Promise<Environment> {
    return this.call("environment_update", { id, input });
  }

  environmentRemove(id: string): Promise<void> {
    return this.call("environment_remove", { id });
  }

  /** Checks a recorded `tools/call` response against the schema listed in its session. */
  messageOutputCheck(messageId: number): Promise<ResponseCheck> {
    return this.call("message_output_check", { messageId });
  }

  messagesQuery(filter: Partial<MessageFilter> = {}): Promise<MessageRecord[]> {
    return this.call("messages_query", { filter });
  }

  serverConnect(id: string, environmentId: string | null): Promise<void> {
    return this.call("server_connect", { id, environmentId });
  }

  serverDisconnect(id: string): Promise<void> {
    return this.call("server_disconnect", { id });
  }

  serverLogs(id: string): Promise<LogEvent[]> {
    return this.call("server_logs", { id });
  }

  serverDetails(id: string): Promise<ServerDetails> {
    return this.call("server_details", { id });
  }

  baselineCallOffers(id: string): Promise<CallOffer[]> {
    return this.call("baseline_call_offers", { id });
  }

  baselineSave(
    id: string,
    path: string,
    calls: SaveCall[],
    ignore: string[],
    environmentId: string | null,
  ): Promise<SaveReport> {
    return this.call("baseline_save", { id, path, calls, ignore, environmentId });
  }

  baselineCalls(id: string, path: string): Promise<CallPlan> {
    return this.call("baseline_calls", { id, path });
  }

  baselineCompare(
    id: string,
    path: string,
    confirmed: ConfirmedCalls | null,
    environmentId: string | null,
  ): Promise<BaselineComparison> {
    return this.call("baseline_compare", { id, path, confirmed, environmentId });
  }

  toolsList(id: string): Promise<ToolInfo[]> {
    return this.call("tools_list", { id });
  }

  resourcesList(id: string): Promise<ResourceInfo[]> {
    return this.call("resources_list", { id });
  }

  resourceTemplatesList(id: string): Promise<ResourceTemplateInfo[]> {
    return this.call("resource_templates_list", { id });
  }

  promptsList(id: string): Promise<PromptInfo[]> {
    return this.call("prompts_list", { id });
  }

  toolCall(request: ToolCallRequest): Promise<ToolCallResult> {
    return this.call("tool_call", { request });
  }

  /** Cancels a running call; resolves to whether it was still running. */
  requestCancel(callId: string): Promise<boolean> {
    return this.call("request_cancel", { callId });
  }

  resourceRead(id: string, uri: string): Promise<unknown> {
    return this.call("resource_read", { id, uri });
  }

  promptGet(id: string, name: string, args: Record<string, string>): Promise<unknown> {
    return this.call("prompt_get", { id, name, arguments: args });
  }

  collectionsTree(): Promise<CollectionTree> {
    return this.call("collections_tree");
  }

  collectionCreate(parentId: string | null, name: string): Promise<CollectionNode> {
    return this.call("collection_create", { parentId, name });
  }

  collectionRename(id: string, name: string): Promise<void> {
    return this.call("collection_rename", { id, name });
  }

  collectionMove(id: string, parentId: string | null): Promise<void> {
    return this.call("collection_move", { id, parentId });
  }

  collectionDelete(id: string): Promise<void> {
    return this.call("collection_delete", { id });
  }

  requestSave(input: SavedRequestInput): Promise<SavedRequest> {
    return this.call("request_save", { input });
  }

  requestUpdate(id: string, input: SavedRequestInput): Promise<void> {
    return this.call("request_update", { id, input });
  }

  requestDelete(id: string): Promise<void> {
    return this.call("request_delete", { id });
  }

  collectionExport(id: string, path: string): Promise<void> {
    return this.call("collection_export", { id, path });
  }

  collectionImport(path: string, parentId: string | null): Promise<ImportReport> {
    return this.call("collection_import", { path, parentId });
  }

  historyList(filter: HistoryFilter = {}): Promise<HistoryEntry[]> {
    return this.call("history_list", { filter });
  }

  historyClear(serverId: string | null): Promise<number> {
    return this.call("history_clear", { serverId });
  }

  /** Runs `az login`; resolves when the user has finished in the browser. */
  azureLogin(tenant: string | null): Promise<void> {
    return this.call("azure_login", { tenant });
  }

  demoServerPath(): Promise<string | null> {
    return this.call("demo_server_path");
  }

  proxyInfo(): Promise<ProxyInfo> {
    return this.call("proxy_info");
  }

  proxySetEnvironment(id: string | null): Promise<void> {
    return this.call("proxy_set_environment", { id });
  }

  /** Opens the browser for OAuth sign-in; resolves when the tokens are stored. */
  oauthSignIn(id: string): Promise<void> {
    return this.call("oauth_sign_in", { id });
  }

  oauthSignOut(id: string): Promise<void> {
    return this.call("oauth_sign_out", { id });
  }

  oauthStatus(id: string): Promise<boolean> {
    return this.call("oauth_status", { id });
  }

  clientEntries(): Promise<ClientEntries> {
    return this.call("client_entries");
  }

  clientRoutePreview(target: EntryRef): Promise<RoutePreview> {
    return this.call("client_route_preview", { target });
  }

  clientRoute(target: EntryRef): Promise<RouteResult> {
    return this.call("client_route", { target });
  }

  clientUnroute(routeId: string, force: boolean): Promise<UnrouteResult> {
    return this.call("client_unroute", { routeId, force });
  }

  importSources(): Promise<ConfigSource[]> {
    return this.call("import_sources");
  }

  importPreview(path: string): Promise<ImportCandidate[]> {
    return this.call("import_preview", { path });
  }

  importApply(servers: ServerInput[]): Promise<ImportSummary> {
    return this.call("import_apply", { servers });
  }
}
