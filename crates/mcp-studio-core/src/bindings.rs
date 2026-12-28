//! TypeScript bindings for every type that crosses the IPC boundary.
//!
//! Register new IPC types in [`ipc_types`]. The `bindings` integration test fails when the checked-in
//! `src/app/core/bindings.ts` is stale; run `pnpm bindings` to regenerate it.

use specta::Types;
use specta_typescript::Typescript;

use crate::{
    baseline::{
        calls::{
            BaselineCall, CallOffer, CallPlan, ConfirmedCalls, PlannedCall, ResponseValues,
            SaveCall, SaveReport,
        },
        Baseline, BaselineComparison, BaselineServer, Change, ChangeKind, ChangeSubject,
        Comparison, Impact, ToolTokens,
    },
    client_formats::{ClientFormat, ClientSource},
    client_import::{ConfigSource, ImportCandidate, ImportSummary},
    client_requests::{
        ClientAnswer, ClientRequest, ClientRequestDone, ClientRequestKind, SamplingSuggestion,
    },
    client_routes::{
        ClientEntries, ClientEntry, EntryKind, EntryRef, RoutePreview, RouteResult, UnreadableFile,
        UnrouteResult,
    },
    collections::{CollectionNode, CollectionTree, ImportReport, SavedRequest, SavedRequestInput},
    compare::{CaseResult, EvalEvent, Variant, VariantResult},
    environments::{Environment, EnvironmentInput},
    events::ProgressEvent,
    events::{
        ConnectionState, ListChangedEvent, ListKind, LogEvent, LogSource, MessageRecord,
        ResourceUpdatedEvent, StatusEvent, ToolDefinitionsEvent,
    },
    explorer::{
        CompletionTarget, Completions, PromptArgumentInfo, PromptInfo, ResourceInfo,
        ResourceTemplateInfo, ServerDetails, ToolInfo, ToolUi,
    },
    flow::{Flow, FlowIssue, FlowIssueCode, FlowValidation, InputDecl, Step, StepKind, ToolRef},
    flow_gen::GeneratedFlow,
    flow_run::{ConfirmEvent, ConfirmRequest, Decision, RunEvent, ToolPolicy},
    flow_runs::{FlowRun, RecordedCall, RunStatus, RunSummary, StepRun, StepStatus},
    flows::FlowRecord,
    history::{HistoryEntry, HistoryFilter},
    lint::{LintFinding, LintReport, LintRule, Severity},
    llm::{
        Completion, CompletionRequest, ContentBlock, Message, ProviderSettings, ProviderStatus,
        ProviderTestResult, Role, StopReason, StreamEvent, ToolDefinition, Usage,
    },
    mcp_registry::{
        McpRegistryDraft, McpRegistryMissingArg, McpRegistryMissingEnv, McpRegistryMissingHeader,
        McpRegistryPackage, McpRegistryPage, McpRegistryRemote, McpRegistryServer,
    },
    message_store::{MessageFilter, ResponseCheck, RetentionPolicy},
    metering::{ContextCost, SessionUsage, ToolCost},
    mock::{
        entries::{MockEntry, MockPayloads},
        Mock, MockHandshake, MockOptions, Unmatched,
    },
    model::AppInfo,
    otlp::{ExportConfig, ExportStatus},
    output_check::{OutputCheck, OutputViolation},
    prices::{Cost, Price},
    proxy::ProxyInfo,
    registry::{ServerDefinition, ServerInput, TransportKind},
    session::{SessionState, ToolCallRequest, ToolCallResult},
    session_file::{MaskedCounts, MaskingRules, RuleCheck, SessionExportPreview, SessionSummary},
    storage::StorageInfo,
    test_suites::{Expectation, TestCase, TestCaseInput, TestSuite, TestSuiteInput},
    tokens::{CountingStatus, TokenSource},
    tool_definitions::{DefinitionChanges, ToolChange, ToolChangeKind},
    trace::{Span, SpanFilter, SpanKind, SpanStatus},
    update::UpdateInfo,
    workspace::{MissingSecret, TableChanges, WorkspaceChanges},
};

/// All types exposed to the frontend.
pub fn ipc_types() -> Types {
    Types::default()
        .register::<AppInfo>()
        .register::<McpRegistryPage>()
        .register::<McpRegistryServer>()
        .register::<McpRegistryPackage>()
        .register::<McpRegistryDraft>()
        .register::<McpRegistryMissingArg>()
        .register::<McpRegistryMissingEnv>()
        .register::<McpRegistryMissingHeader>()
        .register::<McpRegistryRemote>()
        .register::<Mock>()
        .register::<MockEntry>()
        .register::<MockHandshake>()
        .register::<MockOptions>()
        .register::<MockPayloads>()
        .register::<Unmatched>()
        .register::<TransportKind>()
        .register::<ServerInput>()
        .register::<ServerDefinition>()
        .register::<EnvironmentInput>()
        .register::<Environment>()
        .register::<ConnectionState>()
        .register::<StatusEvent>()
        .register::<MessageRecord>()
        .register::<LogSource>()
        .register::<LogEvent>()
        .register::<MessageFilter>()
        .register::<ResponseCheck>()
        .register::<ListKind>()
        .register::<ListChangedEvent>()
        .register::<ResourceUpdatedEvent>()
        .register::<ToolDefinitionsEvent>()
        .register::<DefinitionChanges>()
        .register::<ToolChange>()
        .register::<ToolChangeKind>()
        .register::<SessionState>()
        .register::<SessionSummary>()
        .register::<MaskedCounts>()
        .register::<MaskingRules>()
        .register::<RuleCheck>()
        .register::<SessionExportPreview>()
        .register::<CompletionTarget>()
        .register::<Completions>()
        .register::<ClientRequest>()
        .register::<ClientRequestKind>()
        .register::<ClientRequestDone>()
        .register::<ClientAnswer>()
        .register::<SamplingSuggestion>()
        .register::<ToolInfo>()
        .register::<ToolUi>()
        .register::<ResourceInfo>()
        .register::<ResourceTemplateInfo>()
        .register::<PromptArgumentInfo>()
        .register::<PromptInfo>()
        .register::<ServerDetails>()
        .register::<ProgressEvent>()
        .register::<ToolCallRequest>()
        .register::<ToolCallResult>()
        .register::<OutputCheck>()
        .register::<OutputViolation>()
        .register::<CollectionNode>()
        .register::<SavedRequestInput>()
        .register::<SavedRequest>()
        .register::<CollectionTree>()
        .register::<ImportReport>()
        .register::<ProxyInfo>()
        .register::<ConfigSource>()
        .register::<ImportCandidate>()
        .register::<ImportSummary>()
        .register::<EntryRef>()
        .register::<EntryKind>()
        .register::<ClientEntry>()
        .register::<ClientEntries>()
        .register::<UnreadableFile>()
        .register::<ClientFormat>()
        .register::<ClientSource>()
        .register::<RoutePreview>()
        .register::<RouteResult>()
        .register::<UnrouteResult>()
        .register::<HistoryEntry>()
        .register::<HistoryFilter>()
        .register::<Flow>()
        .register::<Step>()
        .register::<StepKind>()
        .register::<InputDecl>()
        .register::<ToolRef>()
        .register::<FlowIssue>()
        .register::<FlowIssueCode>()
        .register::<FlowValidation>()
        .register::<FlowRecord>()
        .register::<ConfirmEvent>()
        .register::<ConfirmRequest>()
        .register::<Decision>()
        .register::<RunEvent>()
        .register::<ToolPolicy>()
        .register::<FlowRun>()
        .register::<RecordedCall>()
        .register::<RunStatus>()
        .register::<RunSummary>()
        .register::<StepRun>()
        .register::<StepStatus>()
        .register::<UpdateInfo>()
        .register::<TokenSource>()
        .register::<CountingStatus>()
        .register::<Price>()
        .register::<Cost>()
        .register::<ToolCost>()
        .register::<ContextCost>()
        .register::<SessionUsage>()
        .register::<Span>()
        .register::<SpanKind>()
        .register::<SpanStatus>()
        .register::<SpanFilter>()
        .register::<ExportConfig>()
        .register::<ExportStatus>()
        .register::<RetentionPolicy>()
        .register::<StorageInfo>()
        .register::<WorkspaceChanges>()
        .register::<TableChanges>()
        .register::<MissingSecret>()
        .register::<Role>()
        .register::<ContentBlock>()
        .register::<Message>()
        .register::<ToolDefinition>()
        .register::<CompletionRequest>()
        .register::<StopReason>()
        .register::<Usage>()
        .register::<Completion>()
        .register::<StreamEvent>()
        .register::<ProviderTestResult>()
        .register::<ProviderSettings>()
        .register::<ProviderStatus>()
        .register::<LintRule>()
        .register::<Severity>()
        .register::<LintFinding>()
        .register::<LintReport>()
        .register::<Variant>()
        .register::<CaseResult>()
        .register::<VariantResult>()
        .register::<GeneratedFlow>()
        .register::<EvalEvent>()
        .register::<Expectation>()
        .register::<TestCase>()
        .register::<TestCaseInput>()
        .register::<TestSuite>()
        .register::<TestSuiteInput>()
        .register::<BaselineServer>()
        .register::<Baseline>()
        .register::<BaselineCall>()
        .register::<CallOffer>()
        .register::<CallPlan>()
        .register::<PlannedCall>()
        .register::<ConfirmedCalls>()
        .register::<SaveCall>()
        .register::<SaveReport>()
        .register::<ResponseValues>()
        .register::<ChangeKind>()
        .register::<ChangeSubject>()
        .register::<Impact>()
        .register::<Change>()
        .register::<ToolTokens>()
        .register::<Comparison>()
        .register::<BaselineComparison>()
}

/// Renders the TypeScript bindings file.
pub fn typescript_bindings() -> String {
    Typescript::default()
        .header("// Generated from Rust by `pnpm bindings`. DO NOT EDIT.")
        .export(&ipc_types(), specta_serde::Format)
        .expect("IPC types must be exportable to TypeScript")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_contain_app_info() {
        let ts = typescript_bindings();
        assert!(ts.contains("AppInfo"), "{ts}");
        assert!(ts.contains("version: string"), "{ts}");
    }
}
