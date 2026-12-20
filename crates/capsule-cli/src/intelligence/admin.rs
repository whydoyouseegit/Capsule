use super::*;
use crate::args::{AiAction, History, Setup};
use capsule_ai::{ALL, Kind, Status, bounded};
use dialoguer::{Input, Select};

async fn inspect(c: &Config) -> Status {
    let probe = async {
        c.validate()?;
        let key = c.key()?;
        providers::status(c, key.as_deref()).await
    };
    bounded(7, probe).await.unwrap_or_else(|e| Status {
        available: false,
        authenticated: None,
        detail: e.to_string(),
    })
}
fn display(ui: &Ui, k: Kind, s: &Status) {
    ui.field(k.title(), &s.detail);
}
async fn discover(ui: &Ui, config: &Config, local: bool) -> Vec<Value> {
    let mut list = Vec::new();
    for k in ALL {
        let mut c = select_config(config.clone(), Some(k));
        c.local_only |= local;
        let s = if c.local_only && !providers::local(&c) {
            Status {
                available: false,
                authenticated: None,
                detail: "Excluded by local-only mode".into(),
            }
        } else if k == Kind::Compatible && c.endpoint.is_none() {
            Status {
                available: false,
                authenticated: None,
                detail: "Set an API base URL".into(),
            }
        } else {
            inspect(&c).await
        };
        display(ui, k, &s);
        list.push(json!({"provider":k,"status":s}))
    }
    list
}

fn show(ui: &Ui, v: &Value) -> Result<()> {
    ui.message(&serde_json::to_string_pretty(v)?);
    Ok(())
}
pub(super) fn usage(ui: &Ui, ledger: &Ledger) -> Result<Output> {
    let rows = ledger.usage()?;
    if rows.is_empty() {
        ui.message("No AI requests recorded.")
    }
    for r in &rows {
        let count = |field: &str| {
            if r[field].is_null() {
                "N/A".into()
            } else {
                r[field].to_string()
            }
        };
        ui.message(&format!(
            "{} / {} / {}",
            r["provider"].as_str().unwrap_or_default(),
            r["model"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("default"),
            r["instance"].as_str().unwrap_or_default()
        ));
        ui.field(
            "Requests",
            &format!(
                "{} total, {} successful, {} failed",
                r["requests"], r["successful"], r["failed"]
            ),
        );
        ui.field(
            "Tokens",
            &format!(
                "{} input, {} output, {} cached, {} total",
                count("input"),
                count("output"),
                count("cached"),
                count("total")
            ),
        );
        ui.field(
            "Average",
            &format!("{:.0} ms", r["average_ms"].as_f64().unwrap_or_default()),
        );
        if !r["estimated_cost"].is_null() {
            ui.field("Est. cost", &count("estimated_cost"));
        }
    }
    ok(rows)
}

pub(crate) async fn admin(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    ai: &Intelligence,
    action: Option<AiAction>,
) -> Result<Output> {
    pipe.current = "Intelligence";
    let dir = home()?;
    let stored = Config::read(&dir)?;
    let mut c = settings(ai)?;
    match action.unwrap_or(AiAction::Status) {
        AiAction::Setup(opts) => setup(ui, ai, stored, opts).await,
        AiAction::Disable => {
            c = stored;
            c.enabled = false;
            c.save(&dir)?;
            ui.message("AI disabled. Credentials remain in the OS vault.");
            ok(json!({"enabled":false}))
        }
        AiAction::Config => {
            let v = json!(stored);
            show(ui, &v)?;
            ok(v)
        }
        AiAction::Status => {
            ui.field(
                "Intelligence",
                if c.enabled { "Enabled" } else { "Disabled" },
            );
            if !c.enabled && ai.provider.is_none() {
                ui.message("Run cap ai setup to select a provider.");
                return ok(json!({"enabled":false}));
            }
            let s = inspect(&c).await;
            display(ui, c.provider, &s);
            ui.field(
                "Model",
                if c.model.is_empty() {
                    "Provider default"
                } else {
                    &c.model
                },
            );
            ok(json!({"enabled":c.enabled,"provider":c.provider,"model":c.model,"status":s}))
        }
        AiAction::Providers => ok(discover(ui, &stored, ai.local_only).await),
        AiAction::Models => {
            c.validate()?;
            let key = c.key()?;
            let models = bounded(c.timeout, providers::models(&c, key.as_deref())).await?;
            for m in &models {
                ui.message(&policy::clean(m))
            }
            if models.is_empty() {
                ui.message("No model list available. CLI providers can use the configured default.")
            }
            ok(models)
        }
        AiAction::Test => {
            let dir = tempfile::tempdir()?;
            let mut client = Client::new(ui, ai)?;
            let question = "This is a synthetic connectivity test. In the summary say Capsule is ready. Set evidence to an empty array.";
            let input = InputData::empty(
                "<connectivity>",
                dir.path(),
                json!({"project":"capsule-test","language":"Static"}),
            );
            let answer = client.ask(&input, question, false).await?;
            ok(answer)
        }
        AiAction::Usage => usage(ui, &Ledger::open(&dir)?),
        AiAction::History { action: None } => {
            let v = json!(Ledger::open(&dir)?.history(None)?);
            show(ui, &v)?;
            ok(v)
        }
        AiAction::History {
            action: Some(History::Clear),
        } => {
            let n = Ledger::open(&dir)?.clear(None)?;
            ui.field("Cleared", &format!("{n} turns"));
            ok(json!({"cleared":n}))
        }
    }
}

async fn setup(ui: &Ui, ai: &Intelligence, stored: Config, o: Setup) -> Result<Output> {
    let wizard = ai.provider.is_none();
    let kind = if let Some(k) = ai.provider {
        k
    } else {
        ensure!(
            ui.interactive,
            "Choose --provider and --model for non-interactive setup"
        );
        discover(ui, &stored, ai.local_only).await;
        let choices = ALL
            .iter()
            .copied()
            .filter(|k| !ai.local_only || matches!(k, Kind::Ollama | Kind::Lmstudio))
            .collect::<Vec<_>>();
        let idx = Select::new()
            .with_prompt("Provider")
            .items(choices.iter().map(|k| k.title()).collect::<Vec<_>>())
            .interact()?;
        choices[idx]
    };
    let change_provider = stored.provider != kind;
    let mut c = select_config(stored, Some(kind));
    if change_provider {
        c.local_only = ai.local_only;
    }
    c.enabled = true;
    if let Some(url) = o.endpoint {
        c.endpoint = Some(url)
    }
    if wizard && kind == Kind::Compatible && c.endpoint.is_none() {
        c.endpoint = Some(Input::new().with_prompt("API base URL").interact_text()?)
    }
    if let Some(s) = &ai.model {
        c.model = s.clone()
    }
    if let Some(auth) = o.auth {
        ensure!(
            (auth == "cli") == kind.cli() && (!kind.needs_key() || auth == "keyring"),
            "Unsupported authentication for this provider"
        );
        c.use_key = auth == "keyring";
    } else if wizard && !kind.cli() && !kind.needs_key() {
        c.use_key = ui.confirm("Authenticate with a key in the OS credential store?")?
    }
    c.use_key |= kind.needs_key() || o.set_key;
    c.local_only |= ai.local_only;
    if wizard && providers::local(&c) {
        c.local_only = ai.local_only || ui.confirm("Require local-only inference?")?
    }
    macro_rules! set {($($k:ident),*)=>{$(if let Some(v)=o.$k{c.$k=v;})*};}
    set!(
        timeout,
        max_requests,
        max_output,
        max_retries,
        session_budget
    );
    if o.input_rate.is_some() {
        c.input_rate = o.input_rate
    }
    if o.output_rate.is_some() {
        c.output_rate = o.output_rate
    }
    if let Some(n) = ai.context_limit {
        c.context_limit = n
    }
    if wizard {
        c.timeout = Input::new()
            .with_prompt("Request timeout in seconds")
            .default(c.timeout)
            .interact_text()?;
        c.context_limit = Input::new()
            .with_prompt("Context limit in estimated tokens")
            .default(c.context_limit)
            .interact_text()?;
        c.max_requests = Input::new()
            .with_prompt("Max requests per session")
            .default(c.max_requests)
            .interact_text()?;
        c.session_budget = Input::new()
            .with_prompt("Session token budget")
            .default(c.session_budget)
            .interact_text()?;
        c.stream = ui.confirm("Stream supported responses?")?;
    }
    if ai.stream || ai.no_stream {
        c.stream = ai.stream
    }
    c.validate()?;
    if c.use_key && (o.set_key || c.key()?.is_none()) {
        ensure!(
            ui.interactive,
            "An API key must be entered in an interactive terminal. Run cap ai setup"
        );
        let key = ui.input("API key (hidden)", true)?;
        c.store_key(&key)?;
    }
    if wizard && ai.model.is_none() {
        let key = c.key()?;
        if !kind.cli()
            && let Ok(models) = bounded(8, providers::models(&c, key.as_deref())).await
            && !models.is_empty()
        {
            c.model = models[Select::new()
                .with_prompt("Model")
                .items(&models)
                .interact()?]
            .clone();
        } else {
            c.model = Input::<String>::new()
                .with_prompt(if kind.cli() {
                    "Model (empty for CLI default)"
                } else {
                    "Model ID"
                })
                .allow_empty(kind.cli())
                .interact_text()?;
        }
    }
    ensure!(
        kind.cli() || !c.model.is_empty(),
        "Choose --model. Use cap ai models --provider to discover models"
    );
    c.save(&home()?)?;
    let s = inspect(&c).await;
    display(ui, kind, &s);
    ui.message("Configuration saved. Run cap ai test to check generation.");
    ok(json!({"config":c,"status":s}))
}
