//! Puts the parts together. The only place that knows all of them.

use std::error::Error;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::Notify;

use crate::adapters::inbound::commands::{Command, run_key_command, status_text};
use crate::adapters::inbound::http;
use crate::adapters::outbound::cached::Cached;
use crate::adapters::outbound::files::ServerLock;
use crate::adapters::outbound::key_file::KeyFile;
use crate::adapters::outbound::system::{RandomKeys, SystemClock};
use crate::adapters::outbound::tools::claude::Claude;
use crate::adapters::outbound::tools::codex::Codex;
use crate::adapters::outbound::tools::kimi::Kimi;
use crate::adapters::outbound::tools::opencode::OpenCode;
use crate::adapters::outbound::tools::process::{ProcessRunner, delete_leftovers};
use crate::adapters::outbound::usage_file::UsageFile;
use crate::application::chat_service::{ChatParts, ChatService};
use crate::application::key_service::KeyService;
use crate::application::ports::{ChatTool, Clock, ModelCatalog, PlanMeter};
use crate::application::status_service::{StatusParts, StatusService};
use crate::application::toolbox::{Tool, Toolbox};
use crate::config::Config;
use crate::domain::limits::InvalidPolicy;
use crate::domain::model::ProviderId;

const PLAN_USAGE_IS_FRESH_FOR: Duration = Duration::from_secs(60);
const MODEL_LIST_IS_FRESH_FOR: Duration = Duration::from_mins(10);
const TIME_TO_FINISH_WHEN_STOPPING: Duration = Duration::from_secs(10);

pub async fn run(command: Command) -> Result<(), Box<dyn Error>> {
    let home = home_folder()?;
    let config = Config::load(&home)?;
    let app = App { home, config };
    match command {
        Command::Serve { port } => app.serve(port).await?,
        Command::Key { command } => {
            println!("{}", run_key_command(&app.key_service(), command, &address(app.config.port))?)
        }
        Command::Status => {
            let ledger = Arc::new(app.usage_file()?);
            println!("{}", status_text(&app.status_service(app.toolbox(), ledger)?.report().await?));
        }
    }
    Ok(())
}

fn home_folder() -> Result<PathBuf, &'static str> {
    let chosen = std::env::var_os("PLANKEY_HOME").filter(|path| !path.is_empty()).map(PathBuf::from);
    let usual = || std::env::home_dir().map(|home| home.join(".plankey"));
    chosen.or_else(usual).ok_or("could not find your home folder. Set PLANKEY_HOME to a folder for plankey's files")
}

fn address(port: u16) -> String {
    format!("http://{}:{port}/v1", Ipv4Addr::LOCALHOST)
}

struct App {
    home: PathBuf,
    config: Config,
}

impl App {
    async fn serve(&self, port: Option<u16>) -> Result<(), Box<dyn Error>> {
        let _lock = ServerLock::take(&self.home)?;
        // Twice the limit, in case the last run was started with a longer one.
        delete_leftovers(&std::env::temp_dir(), self.config.timeout() * 2);
        let ledger = Arc::new(self.usage_file()?);
        ledger.compact(SystemClock.now())?;

        let toolbox = self.toolbox();
        let chat = self.chat_service(toolbox.clone(), ledger.clone())?;
        let status = self.status_service(toolbox, ledger)?;

        // Never another address: the keys are meant for apps on this PC only.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port.unwrap_or(self.config.port))).await?;
        let port = listener.local_addr()?.port();
        println!("plankey is ready. Address for your apps: {}", address(port));
        println!("Plans and usage: http://{}:{port}/  Stop with Ctrl+C", Ipv4Addr::LOCALHOST);

        let stopping = Arc::new(Notify::new());
        let ctrl_c = wait_for_ctrl_c(stopping.clone());
        let server = axum::serve(listener, http::router(chat, status)).with_graceful_shutdown(ctrl_c);
        tokio::select! {
            result = server.into_future() => result?,
            () = async { stopping.notified().await; tokio::time::sleep(TIME_TO_FINISH_WHEN_STOPPING).await } => {}
        }
        Ok(())
    }

    fn key_service(&self) -> KeyService {
        KeyService::new(Arc::new(self.key_file()), Arc::new(RandomKeys), Arc::new(SystemClock))
    }

    fn chat_service(&self, tools: Toolbox, ledger: Arc<UsageFile>) -> Result<ChatService, InvalidPolicy> {
        Ok(ChatService::new(ChatParts {
            tools,
            keys: Arc::new(self.key_file()),
            secrets: Arc::new(RandomKeys),
            ledger,
            clock: Arc::new(SystemClock),
            plan_policy: self.config.plan_policy()?,
            app_policy: self.config.app_policy()?,
            max_parallel: self.config.max_parallel.get(),
        }))
    }

    fn status_service(&self, tools: Toolbox, ledger: Arc<UsageFile>) -> Result<StatusService, InvalidPolicy> {
        Ok(StatusService::new(StatusParts {
            tools,
            keys: Arc::new(self.key_file()),
            ledger,
            clock: Arc::new(SystemClock),
            plan_policy: self.config.plan_policy()?,
            app_policy: self.config.app_policy()?,
        }))
    }

    fn toolbox(&self) -> Toolbox {
        let runner = Arc::new(ProcessRunner::new(self.config.tools.clone(), self.config.timeout()));
        let opencode = || OpenCode::new(runner.clone(), self.config.opencode_providers.clone());
        Toolbox::default()
            .with(ProviderId::Claude, tool(|| Claude::new(runner.clone())))
            .with(ProviderId::Codex, tool(|| Codex::new(runner.clone())))
            .with(ProviderId::OpenCode, tool(opencode))
            .with(ProviderId::Kimi, tool(|| Kimi::new(runner.clone())))
    }

    fn key_file(&self) -> KeyFile {
        KeyFile::new(self.home.join("keys.json"))
    }

    fn usage_file(&self) -> Result<UsageFile, crate::application::ports::StoreError> {
        UsageFile::open(self.home.join("usage.jsonl"))
    }
}

/// One adapter plays all three parts of a tool; two of them are worth caching.
fn tool<T: ChatTool + PlanMeter + ModelCatalog + 'static>(adapter: impl Fn() -> T) -> Tool {
    Tool {
        chat: Arc::new(adapter()),
        meter: Arc::new(Cached::new(adapter(), PLAN_USAGE_IS_FRESH_FOR)),
        catalog: Arc::new(Cached::new(adapter(), MODEL_LIST_IS_FRESH_FOR)),
    }
}

async fn wait_for_ctrl_c(stopping: Arc<Notify>) {
    if tokio::signal::ctrl_c().await.is_err() {
        // Without the signal there is nothing to wait for; keep serving.
        std::future::pending::<()>().await;
    }
    println!("Stopping...");
    stopping.notify_one();
}
