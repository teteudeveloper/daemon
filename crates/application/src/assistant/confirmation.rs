use std::time::{Duration, Instant};

use daemon_domain::{
    approval::{AwaitingAction, PendingAction, Reply, Resolution},
    audit::{AuditEntry, Stage},
    state::AssistantState,
};

use super::{Assistant, Request, Said, note, now};

/// Another device takes longer to reach a button, and to send what was said.
const REMOTE_DELAY: Duration = Duration::from_secs(7);

impl Assistant {
    pub(super) async fn ask(&mut self, pending: PendingAction, request: Request) {
        let user = &self.config.assistant.address_user_as;
        let question = format!("{} Confirma, {user}?", pending.description());
        // Without hearing the whole question, nobody can answer it.
        match self.say(&question).await {
            Said::Heard => {}
            Said::Failed => {
                self.enter(AssistantState::Idle);
                return;
            }
            Said::Interrupted => {
                let (Request::Model(mut turn) | Request::Direct(mut turn)) = request;
                if self.agent.offers(pending.tool()) {
                    turn.failed(pending.tool(), "the user interrupted the question");
                    self.history.add(turn.close("Cancelado."), now());
                }
                return;
            }
        }
        self.asked_again = false;
        self.turn = Some(request);
        self.await_reply(pending.question_finished(now(), self.window()));
    }

    /// Short words are easily misheard. Asking once more is safer than guessing,
    /// and doing it only once keeps a television from prolonging the question.
    pub(super) async fn ask_again(&mut self, awaiting: AwaitingAction) {
        self.asked_again = true;
        let user = &self.config.assistant.address_user_as;
        let word = &self.config.security.confirmation_words[0];
        let text = format!("Não entendi, {user}. Diga {word} ou cancela.");
        match self.say(&text).await {
            Said::Heard => self.await_reply(awaiting.question_repeated(now(), self.window())),
            Said::Failed => {
                self.turn = None;
                self.enter(AssistantState::Idle);
            }
            Said::Interrupted => {
                self.record_answer(&awaiting, Stage::Cancelled);
                self.forsake(&awaiting, "the user interrupted the question");
            }
        }
    }

    pub(super) fn window(&self) -> Duration {
        let window = Duration::from_secs(self.config.security.confirmation_seconds);
        if self.is_remote {
            window + REMOTE_DELAY
        } else {
            window
        }
    }

    pub(super) fn await_reply(&mut self, awaiting: AwaitingAction) {
        self.enter(AssistantState::AwaitingConfirmation {
            action_id: awaiting.id(),
            expires_at: awaiting.expires_at(),
        });
        self.pending = Some(awaiting);
        // Only what is said after the question answers it.
        self.heard = None;
        self.listening_since = now();
    }

    /// Keeps, for the model, that what was asked for was not done.
    pub(super) fn forsake(&mut self, awaiting: &AwaitingAction, reason: &str) {
        let (tool, _) = awaiting.proposal();
        if let Some(Request::Model(mut turn) | Request::Direct(mut turn)) = self.turn.take()
            && self.agent.offers(tool)
        {
            turn.failed(tool, reason);
            self.history.add(turn.close("Cancelado."), now());
        }
    }

    pub(super) async fn on_reply(&mut self, spoken: &str, heard_at: Instant) {
        let Some(awaiting) = self.pending.take() else {
            self.enter(AssistantState::Idle);
            return;
        };
        let user = self.config.assistant.address_user_as.clone();
        let reply = self.rules.read(spoken);
        if heard_at >= awaiting.expires_at() {
            self.record_answer(&awaiting, Stage::Expired);
            self.forsake(&awaiting, "the user did not confirm it in time");
        } else if reply == Reply::Cancel {
            self.record_answer(&awaiting, Stage::Cancelled);
            self.forsake(&awaiting, "the user cancelled it");
        }
        match awaiting.resolve(reply, heard_at) {
            Resolution::Approved(action) => {
                let tool = action.tool().to_owned();
                let report = self.execute(action, Stage::Confirmed).await;
                match self.turn.take() {
                    // Without anything to say, the computer is being turned off.
                    Some(Request::Model(mut turn))
                        if !report.said.is_empty() && !self.is_interrupted() =>
                    {
                        note(&mut turn, &tool, report.result);
                        self.converse(turn).await;
                    }
                    Some(Request::Model(turn) | Request::Direct(turn)) => {
                        self.answer(turn, &tool, report).await;
                    }
                    None => self.respond(&report.said).await,
                }
            }
            Resolution::Cancelled => {
                self.respond(&format!("Cancelado, {user}.")).await;
            }
            Resolution::Expired => {
                self.respond(&format!("O prazo acabou, {user}. Cancelei."))
                    .await;
            }
            Resolution::StillWaiting(awaiting) if spoken.is_empty() || self.asked_again => {
                self.pending = Some(awaiting);
            }
            Resolution::StillWaiting(awaiting) => self.ask_again(awaiting).await,
        }
    }

    pub(super) fn record_answer(&self, awaiting: &AwaitingAction, stage: Stage) {
        let (tool, args) = awaiting.proposal();
        self.record(&AuditEntry {
            action: Some(awaiting.id().get()),
            tool,
            args,
            stage,
            detail: None,
        });
    }
}
