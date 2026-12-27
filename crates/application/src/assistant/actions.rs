use std::{path::PathBuf, time::Duration};

use daemon_config::load_pronunciations;
use daemon_domain::{
    action::{ToolContext, ToolError, ToolOutcome},
    approval::{ApprovedAction, Decision, propose},
    audit::{AuditEntry, Stage},
    listening::InputMode,
    normalize::Normalizer,
    state::AssistantState,
};
use serde_json::{Value, json};
use tracing::{error, info, warn};

use crate::tools::{ForgetEverythingTool, PronounceTool, RenameTool};

use super::{Assistant, Attempt, Report, matcher};

/// To find out what a request would do.
const PREPARATION: Duration = Duration::from_secs(15);

impl Assistant {
    /// Finds out what a request would do and, if it is harmless, does it.
    pub(super) async fn attempt(&mut self, name: &str, args: Value) -> Attempt {
        let Some(tool) = self.tools.get(name).cloned() else {
            error!(tool = name, "unknown tool");
            return Attempt::Done(self.failure());
        };
        let asked = args.clone();
        let decision = tokio::time::timeout(PREPARATION, propose(tool.as_ref(), args))
            .await
            .unwrap_or(Err(ToolError::TimedOut));
        Attempt::Done(match decision {
            Ok(Decision::Approved(action)) => self.execute(action, Stage::Allowed).await,
            Ok(Decision::NeedsConfirmation(pending)) => {
                return Attempt::NeedsConfirmation(pending);
            }
            Ok(Decision::Forbidden { reason }) => {
                self.record(&AuditEntry {
                    action: None,
                    tool: name,
                    args: &asked,
                    stage: Stage::Forbidden,
                    detail: Some(&reason),
                });
                let mut report = self.refusal(&reason);
                // Or the model asks whether the user is sure, for nothing.
                report.result = Err(format!(
                    "{reason}. Isto é proibido, e nenhuma confirmação muda isso: diga que não vai \
                     fazer, sem perguntar se ele tem certeza"
                ));
                report
            }
            // Nothing was done, because there was nothing to act on.
            Err(ToolError::Refused(reason)) => self.refusal(&reason),
            Err(error) => {
                error!(tool = name, %error, "could not prepare the action");
                self.failure()
            }
        })
    }

    pub(super) async fn execute(&mut self, action: ApprovedAction, approval: Stage) -> Report {
        let name = action.tool().to_owned();
        let Some(tool) = self.tools.get(&name).cloned() else {
            error!(tool = name, "unknown tool");
            return self.failure();
        };
        let (id, args) = (action.id(), action.args().clone());
        let entry = |stage, detail| AuditEntry {
            action: Some(id.get()),
            tool: &name,
            args: &args,
            stage,
            detail,
        };
        self.enter(AssistantState::Executing { action_id: id });
        if name == ForgetEverythingTool::NAME {
            self.stop_saving().await;
        }
        // Written before, because turning off the computer leaves no time after.
        if !self.record(&entry(approval, None)) && approval == Stage::Confirmed {
            return self.refusal("não consegui registrar a ação, então não a executei");
        }

        let context = ToolContext {
            timeout: tool.time_limit(),
            working_directory: PathBuf::from("/"),
        };
        let work = tokio::time::timeout(tool.time_limit(), tool.execute(action, context));
        // The others cannot be left half done, so nobody is listened to.
        let result = if tool.can_interrupt(&args) {
            self.capture.set_mode(InputMode::Overhearing);
            let looks = self.looks();
            let outcome = tokio::select! {
                result = work => Ok(result),
                interruption = self.ears(looks).interruption() => Err(interruption),
            };
            match outcome {
                Ok(result) => {
                    self.capture.set_mode(InputMode::Listening);
                    result
                }
                Err(interruption) => {
                    self.record(&entry(Stage::Cancelled, None));
                    self.interrupt(interruption);
                    return Report {
                        said: "Interrompido.".to_owned(),
                        result: Err("the user interrupted it".to_owned()),
                    };
                }
            }
        } else {
            work.await
        }
        .unwrap_or(Err(ToolError::TimedOut));
        match result {
            Ok(ToolOutcome::Verified { data }) => {
                info!(tool = name, "action completed");
                self.record(&entry(Stage::Verified, None));
                Report {
                    said: self.describe_success(&name, &data),
                    result: Ok(data),
                }
            }
            Ok(ToolOutcome::Unverified { mut data, reason }) => {
                warn!(tool = name, reason, "action not verified");
                self.record(&entry(Stage::Unverified, Some(&reason)));
                let said = match data["summary"].as_str() {
                    Some(summary) => self.address(summary),
                    None => "Fiz o pedido, mas não consegui verificar o resultado.".to_owned(),
                };
                if let Some(data) = data.as_object_mut() {
                    data.insert("verified".to_owned(), json!(false));
                }
                Report {
                    said,
                    result: Ok(data),
                }
            }
            Err(error) => {
                error!(tool = name, %error, "action failed");
                self.record(&entry(Stage::Failed, Some(&error.to_string())));
                match error {
                    ToolError::Refused(reason) => self.refusal(&reason),
                    _ => self.failure(),
                }
            }
        }
    }

    pub(super) fn refusal(&self, reason: &str) -> Report {
        let user = &self.config.assistant.address_user_as;
        Report {
            said: format!("Não deu, {user}: {}.", reason.trim_end_matches('.')),
            result: Err(reason.to_owned()),
        }
    }

    pub(super) fn failure(&self) -> Report {
        self.show_failure();
        let user = &self.config.assistant.address_user_as;
        Report {
            said: format!("Não consegui concluir, {user}. Os detalhes estão no registro."),
            result: Err("a ação falhou".to_owned()),
        }
    }

    /// Returns whether the entry was written.
    pub(super) fn record(&self, entry: &AuditEntry<'_>) -> bool {
        match self.audit.record(entry) {
            Ok(()) => true,
            Err(error) => {
                error!(%error, "could not write to the audit log");
                false
            }
        }
    }

    /// Also applies at once what changed in the assistant itself.
    pub(super) fn describe_success(&mut self, tool: &str, data: &Value) -> String {
        if tool == RenameTool::NAME
            && let Some(name) = data["name"].as_str()
        {
            self.config.assistant.name = name.to_owned();
            self.config.assistant.aliases.clear();
            self.matcher = matcher(&self.config);
            let user = &self.config.assistant.address_user_as;
            return format!("Pronto, {user}. Agora pode me chamar de {name}.");
        }
        if tool == ForgetEverythingTool::NAME {
            self.drop_conversation();
        }
        if tool == PronounceTool::NAME {
            match load_pronunciations(&self.dictionary) {
                Ok(terms) => self.voice.normalizer = Normalizer::new(terms),
                Err(error) => error!(%error, "could not reload the pronunciations"),
            }
        }
        self.address(data["summary"].as_str().unwrap_or("Pronto."))
    }
}
