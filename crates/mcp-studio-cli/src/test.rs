//! `mcp-studio-cli test`: asks a model every case of a test suite file, offering it the tools of the
//! suite's server, and checks what it would do. No tool is called.
//!
//! What can be checked before the server is started (files, server name, secrets, model key) ends
//! the program with exit code 2, as does a `--junit` report that cannot be created or written; else
//! the cases decide.

use std::{path::PathBuf, process::ExitCode, sync::Arc};

use async_trait::async_trait;
use mcp_studio_core::{
    compare::{self, VariantResult},
    flow_live::SessionTools,
    flow_run::ToolRunner,
    llm::{
        Completion, CompletionRequest, LlmError, LlmErrorKind, LlmProvider, ProviderSettings,
        StreamEvent, OPENAI_KEY_NAME,
    },
    secrets::SecretStore,
    test_suites::{self, TestCase, TestSuite},
    tokens::ANTHROPIC_KEY_NAME,
};
use mcp_studio_llm::{ProviderKind, ResolvedModel};
use tokio_util::sync::CancellationToken;

use crate::{
    common::{self, complain, read, say, usage_error, Registered, Watched},
    processes::Descendants,
    report::{self, Format, JunitFile, Tested},
    servers,
};

const AFTER_HELP: &str = "\
Models:
  claude-sonnet-5-5 or anthropic:<model>, openai:<model>, ollama:<model>
  One request per case is made; a paid API charges for them. No tool of the server is called.

Secrets:
  The model key comes from ANTHROPIC_API_KEY or OPENAI_API_KEY, or from
  MCP_STUDIO_SECRET_<NAME>, as do the `keyring:<name>` values of the servers file. An
  OpenAI-compatible endpoint given with --openai-url may need no key.

Exit codes:
  0  every case passed
  1  a case failed or its model call failed, the server could not be connected, or the run was
     cancelled (Ctrl-C, --timeout)
  2  usage or configuration error: unreadable or invalid file, a suite without cases, unknown
     server, missing secret or model key, invalid address, a --junit file that cannot be written";

/// Run a test suite file and report each case.
#[derive(Debug, clap::Args)]
#[command(after_help = AFTER_HELP)]
pub struct TestArgs {
    /// The suite, a YAML file
    #[arg(value_name = "SUITE.YAML")]
    suite: PathBuf,

    /// The server the suite names, in a client config in the `mcpServers` JSON format
    #[arg(long, value_name = "FILE")]
    servers: PathBuf,

    /// The model that is asked, as `provider:model` (no provider means Anthropic)
    #[arg(long, value_name = "PROVIDER:MODEL")]
    model: String,

    /// How the results are printed
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,

    /// Also write a JUnit XML report to this file, one test case per case of the suite
    #[arg(long, value_name = "FILE")]
    junit: Option<PathBuf>,

    /// Cancel the run after this many seconds
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..))]
    timeout: Option<u64>,

    /// The address of Ollama [default: http://localhost:11434]
    #[arg(long, value_name = "URL")]
    ollama_url: Option<String>,

    /// The address of an OpenAI-compatible API [default: https://api.openai.com]
    #[arg(long, value_name = "URL")]
    openai_url: Option<String>,
}

/// Runs the command and returns the exit code.
pub fn main(args: TestArgs) -> ExitCode {
    let secrets = common::take_secrets();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return usage_error(&format!("could not start: {error}")),
    };
    match runtime.block_on(run(args, secrets)) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => usage_error(&message),
    }
}

/// What can be known before anything runs.
struct Prepared {
    server: String,
    suite: TestSuite,
    model: ResolvedModel,
    model_key: Option<String>,
    servers: Registered,
}

fn load_suite(args: &TestArgs) -> Result<(String, TestSuite), String> {
    let file = args.suite.display();
    let (server, input) =
        test_suites::from_yaml(&read(&args.suite)?).map_err(|e| format!("{file}: {e}"))?;
    // Passing without having asked anything would hide a broken file in CI.
    if input.cases.is_empty() {
        return Err(format!("{file}: the suite has no cases"));
    }
    let cases = input
        .cases
        .into_iter()
        .enumerate()
        .map(|(index, case)| TestCase {
            id: (index + 1).to_string(),
            input: case.input,
            expectation: case.expectation,
            notes: case.notes,
        })
        .collect();
    let suite = TestSuite {
        id: String::new(),
        server_id: String::new(),
        name: input.name,
        system_prompt: input.system_prompt,
        cases,
        updated_at: 0,
    };
    Ok((server, suite))
}

/// The provider for `--model` and its key, which must be there where one is needed.
fn model_for(
    args: &TestArgs,
    secrets: &dyn SecretStore,
) -> Result<(ResolvedModel, Option<String>), String> {
    let settings = mcp_studio_llm::normalize_settings(ProviderSettings {
        ollama_url: args.ollama_url.clone().unwrap_or_default(),
        openai_url: args.openai_url.clone().unwrap_or_default(),
    })
    .map_err(|e| e.to_string())?;
    let fail = |message: String| format!("the model {:?} cannot be used: {message}", args.model);
    let resolved =
        mcp_studio_llm::resolve(&settings, secrets, &args.model).map_err(|e| fail(e.message))?;
    let (name, required) = match mcp_studio_llm::split_model(&args.model).0 {
        ProviderKind::Anthropic => (ANTHROPIC_KEY_NAME, true),
        // Other endpoints of this kind, such as a local one, often take no key.
        ProviderKind::OpenAi => (
            OPENAI_KEY_NAME,
            settings.openai_url == ProviderSettings::default().openai_url,
        ),
        ProviderKind::Ollama => return Ok((resolved, None)),
    };
    let key = secrets.get(name).map_err(|e| fail(e.to_string()))?;
    if required && key.is_none() {
        let hint = secrets.missing_hint(name).unwrap_or_default();
        return Err(fail(format!("its key is missing: {hint}")));
    }
    Ok((resolved, key))
}

async fn prepare(args: &TestArgs, secrets: Arc<dyn SecretStore>) -> Result<Prepared, String> {
    let (server, suite) = load_suite(args)?;
    let servers_file = args.servers.display().to_string();
    let definitions = servers::select(
        &read(&args.servers)?,
        std::slice::from_ref(&server),
        "the suite",
        &servers_file,
    )?;
    let (model, model_key) = model_for(args, secrets.as_ref())?;
    let servers = common::register(&definitions, &servers_file, secrets).await?;
    Ok(Prepared {
        server,
        suite,
        model,
        model_key,
        servers,
    })
}

/// The error of a case that was cancelled, as `evaluate_variant` names it.
const CANCELLED: &str = "cancelled";

/// Ends a model call when the run is cancelled; `evaluate_variant` alone only skips the cases that
/// have not started.
struct Cancellable {
    provider: Arc<dyn LlmProvider>,
    cancel: CancellationToken,
}

impl Cancellable {
    async fn or_cancelled(
        &self,
        call: impl std::future::Future<Output = Result<Completion, LlmError>> + Send,
    ) -> Result<Completion, LlmError> {
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => {
                Err(LlmError::new(LlmErrorKind::Other, CANCELLED))
            }
            done = call => done,
        }
    }
}

#[async_trait]
impl LlmProvider for Cancellable {
    fn name(&self) -> &str {
        self.provider.name()
    }

    async fn complete(&self, request: &CompletionRequest) -> Result<Completion, LlmError> {
        self.or_cancelled(self.provider.complete(request)).await
    }

    async fn stream(
        &self,
        request: &CompletionRequest,
        on_event: &mut (dyn FnMut(StreamEvent) + Send),
    ) -> Result<Completion, LlmError> {
        self.or_cancelled(self.provider.stream(request, on_event))
            .await
    }
}

/// Whether every case passed.
async fn run(args: TestArgs, secrets: Arc<dyn SecretStore>) -> Result<bool, String> {
    let interrupted =
        common::interrupted().map_err(|e| format!("could not listen for Ctrl-C: {e}"))?;
    let Prepared {
        server,
        suite,
        model,
        model_key,
        servers,
    } = prepare(&args, secrets).await?;
    let redactor = common::redactor(servers.secret_values.into_iter().chain(model_key).collect());
    let junit = args.junit.as_deref().map(JunitFile::create).transpose()?;

    let descendants = Arc::new(Descendants::default());
    common::kill_on_panic(&descendants);
    let cancel = CancellationToken::new();
    let watcher = common::watch(interrupted, args.timeout, &cancel, &descendants);

    let tools = Watched {
        tools: SessionTools {
            sessions: servers.sessions.clone(),
            registry: servers.registry,
            environment_id: None,
        },
        descendants: descendants.clone(),
        http_servers: servers.http_servers,
    };
    let work = {
        let (server, suite, cancel) = (server.clone(), suite.clone(), cancel.clone());
        let ResolvedModel { provider, model } = model;
        async move {
            let listed = tokio::select! {
                biased;
                () = cancel.cancelled() => Ok(Vec::new()),
                listed = tools.list_tools(&server) => listed,
            };
            // A connection that failed because of the cancellation is reported as cancelled.
            let listed = match listed {
                Err(error) if !cancel.is_cancelled() => return Err(error),
                listed => listed.unwrap_or_default(),
            };
            let provider = Cancellable {
                provider,
                cancel: cancel.clone(),
            };
            Ok::<VariantResult, String>(
                compare::evaluate_variant(
                    &provider,
                    &model,
                    &listed,
                    &suite,
                    &compare::baseline(),
                    &cancel,
                    &|_| {},
                )
                .await,
            )
        }
    };
    let finished = common::then_disconnect(work, &servers.sessions, &descendants).await;
    let timed_out = watcher.stop();

    let finished = finished.unwrap_or_else(|| Err("the run stopped unexpectedly".to_owned()));
    let result = match finished {
        Ok(result) => result,
        Err(error) => {
            complain(&format!("error: {}", redactor.redact(&error)));
            if let Some(junit) = junit {
                junit.write(&report::failed_suite_junit(&suite.name, &error, &redactor))?;
            }
            return Ok(false);
        }
    };

    let tested = Tested {
        suite: &suite.name,
        server: &server,
        model: &args.model,
        result: &result,
    };
    for line in report::lines(&tested, args.format, &redactor) {
        say(&line);
    }
    // The timer may also fire after the last case was answered.
    let cut_short = result
        .results
        .iter()
        .any(|case| case.error.as_deref() == Some(CANCELLED));
    if timed_out && cut_short {
        complain(&format!(
            "error: the run took longer than {} seconds (--timeout)",
            args.timeout.unwrap_or_default()
        ));
    }
    if let Some(junit) = junit {
        junit.write(&report::suite_junit(&suite.name, &result, &redactor))?;
    }
    Ok(result.passed == result.total)
}
