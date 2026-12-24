//! The model proposes, this module decides. An [`ApprovedAction`] is the only way
//! to run a tool, and it can only be obtained here.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{
    action::{ActionId, Risk, Tool, ToolError},
    text::fold,
};

/// Proof that one action, with these exact arguments, may run once.
///
/// It cannot be built elsewhere nor cloned, and using it consumes it:
///
/// ```compile_fail
/// fn reuse(action: daemon_domain::approval::ApprovedAction) {
///     let _ = action.into_args_for("volume");
///     let _ = action.into_args_for("volume");
/// }
/// ```
///
/// ```compile_fail
/// fn duplicate(action: daemon_domain::approval::ApprovedAction) {
///     let _ = action.clone();
/// }
/// ```
#[derive(Debug)]
pub struct ApprovedAction {
    id: ActionId,
    tool: String,
    args: Value,
}

impl ApprovedAction {
    pub fn id(&self) -> ActionId {
        self.id
    }

    pub fn tool(&self) -> &str {
        &self.tool
    }

    /// What was approved, for the record.
    pub fn args(&self) -> &Value {
        &self.args
    }

    /// Hands over the arguments, only to the tool they were approved for.
    pub fn into_args_for(self, tool: &str) -> Result<Value, ToolError> {
        if self.tool == tool {
            Ok(self.args)
        } else {
            Err(ToolError::WrongTool {
                approved: self.tool,
                requested: tool.to_owned(),
            })
        }
    }
}

#[derive(Debug)]
pub enum Decision {
    Approved(ApprovedAction),
    NeedsConfirmation(PendingAction),
    Forbidden { reason: String },
}

/// Finds the exact target of a request and classifies it.
pub async fn propose(tool: &dyn Tool, args: Value) -> Result<Decision, ToolError> {
    Ok(evaluate(tool, tool.resolve(args).await?))
}

/// Classifies a proposal. Every new proposal, even an identical one, starts over.
pub fn evaluate(tool: &dyn Tool, args: Value) -> Decision {
    let risk = tool.assess(&args);
    let description = tool.describe(&args);
    let action = ApprovedAction {
        id: ActionId::next(),
        tool: tool.spec().name,
        args,
    };
    match risk {
        Risk::Safe => Decision::Approved(action),
        Risk::Confirm { reason } => Decision::NeedsConfirmation(PendingAction {
            action,
            description,
            reason,
        }),
        Risk::Forbidden { reason } => Decision::Forbidden { reason },
    }
}

/// An action whose question has not been fully spoken yet.
#[derive(Debug)]
pub struct PendingAction {
    action: ApprovedAction,
    description: String,
    reason: String,
}

impl PendingAction {
    pub fn id(&self) -> ActionId {
        self.action.id
    }

    pub fn tool(&self) -> &str {
        self.action.tool()
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Starts the countdown. Call it when the spoken question ends, not before.
    pub fn question_finished(self, now: Instant, window: Duration) -> AwaitingAction {
        AwaitingAction {
            action: self.action,
            expires_at: now + window,
        }
    }
}

/// An action waiting for the user's answer.
#[derive(Debug)]
pub struct AwaitingAction {
    action: ApprovedAction,
    expires_at: Instant,
}

#[derive(Debug)]
pub enum Resolution {
    Approved(ApprovedAction),
    Cancelled,
    Expired,
    StillWaiting(AwaitingAction),
}

impl AwaitingAction {
    pub fn id(&self) -> ActionId {
        self.action.id
    }

    /// What is being asked, for the record. It is not an approval.
    pub fn proposal(&self) -> (&str, &Value) {
        (&self.action.tool, &self.action.args)
    }

    pub fn expires_at(&self) -> Instant {
        self.expires_at
    }

    /// Restarts the countdown after the question was repeated.
    pub fn question_repeated(self, now: Instant, window: Duration) -> Self {
        Self {
            expires_at: now + window,
            ..self
        }
    }

    /// `heard_at` is when the user started answering, so that a slow
    /// transcription does not expire an answer given in time.
    pub fn resolve(self, reply: Reply, heard_at: Instant) -> Resolution {
        if heard_at >= self.expires_at {
            return Resolution::Expired;
        }
        match reply {
            Reply::Confirm => Resolution::Approved(self.action),
            Reply::Cancel => Resolution::Cancelled,
            Reply::Unrecognized => Resolution::StillWaiting(self),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Confirm,
    Cancel,
    Unrecognized,
}

const CANCEL_WORDS: &[&str] = &[
    "nao", "cancela", "cancelar", "cancele", "no", "cancel", "annulla",
];

/// Too easy to say by accident to authorize anything.
const WEAK_WORDS: &[&str] = &[
    "sim", "ta", "ok", "okay", "yes", "si", "uhum", "aham", "isso",
];

/// Fixed rules for reading a confirmation; the model takes no part in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmationRules {
    accepted: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidConfirmationWords {
    #[error("informe ao menos uma palavra de confirmação")]
    Empty,
    #[error("\"{0}\" não tem letras")]
    Blank(String),
    #[error("\"{0}\" é comum demais para confirmar uma ação")]
    TooCommon(String),
    #[error("\"{0}\" contém uma palavra que cancela a ação")]
    Cancels(String),
}

impl ConfirmationRules {
    pub fn new<S: AsRef<str>>(words: &[S]) -> Result<Self, InvalidConfirmationWords> {
        if words.is_empty() {
            return Err(InvalidConfirmationWords::Empty);
        }
        let accepted = words
            .iter()
            .map(|word| {
                let original = word.as_ref();
                let folded = fold(original);
                if folded.is_empty() {
                    Err(InvalidConfirmationWords::Blank(original.to_owned()))
                } else if WEAK_WORDS.contains(&folded.as_str()) {
                    Err(InvalidConfirmationWords::TooCommon(original.to_owned()))
                } else if has_cancel_word(&folded) {
                    Err(InvalidConfirmationWords::Cancels(original.to_owned()))
                } else {
                    Ok(folded)
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { accepted })
    }

    /// Confirming requires the exact phrase; a cancel word anywhere is enough to
    /// cancel, so that "não confirmo" never confirms.
    pub fn read(&self, spoken: &str) -> Reply {
        let folded = fold(spoken);
        if has_cancel_word(&folded) {
            Reply::Cancel
        } else if self.accepted.contains(&folded) {
            Reply::Confirm
        } else {
            Reply::Unrecognized
        }
    }
}

fn has_cancel_word(folded: &str) -> bool {
    folded.split(' ').any(|word| CANCEL_WORDS.contains(&word))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use async_trait::async_trait;
    use serde_json::json;

    use super::*;
    use crate::action::{ToolContext, ToolOutcome, ToolSpec};

    const WINDOW: Duration = Duration::from_secs(8);

    struct FakeTool(Risk);

    #[async_trait]
    impl Tool for FakeTool {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                name: "fake".to_owned(),
                description: "Does nothing".to_owned(),
                parameters: json!({}),
            }
        }

        fn assess(&self, _: &Value) -> Risk {
            self.0.clone()
        }

        fn describe(&self, args: &Value) -> String {
            format!("Vou usar {args}")
        }

        async fn execute(
            &self,
            action: ApprovedAction,
            _: ToolContext,
        ) -> Result<ToolOutcome, ToolError> {
            Ok(ToolOutcome::Verified {
                data: action.into_args_for("fake")?,
            })
        }
    }

    fn awaiting(args: Value, now: Instant) -> AwaitingAction {
        let tool = FakeTool(Risk::Confirm {
            reason: "teste".to_owned(),
        });
        match evaluate(&tool, args) {
            Decision::NeedsConfirmation(pending) => pending.question_finished(now, WINDOW),
            other => panic!("expected a confirmation request, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn confirmed_action_runs_with_the_original_arguments() {
        let now = Instant::now();
        let args = json!({"path": "Projetos"});
        let resolution = awaiting(args.clone(), now).resolve(Reply::Confirm, now);
        let Resolution::Approved(action) = resolution else {
            panic!("expected approval, got {resolution:?}");
        };
        let ctx = ToolContext {
            timeout: WINDOW,
            working_directory: PathBuf::from("/"),
        };
        let outcome = FakeTool(Risk::Safe).execute(action, ctx).await.unwrap();
        assert_eq!(outcome, ToolOutcome::Verified { data: args });
    }

    #[test]
    fn late_confirmation_is_refused() {
        let now = Instant::now();
        let resolution = awaiting(json!({}), now).resolve(Reply::Confirm, now + WINDOW);
        assert!(matches!(resolution, Resolution::Expired));
    }

    #[test]
    fn unrecognized_reply_keeps_the_same_deadline() {
        let now = Instant::now();
        let action = awaiting(json!({}), now);
        let deadline = action.expires_at();
        match action.resolve(Reply::Unrecognized, now) {
            Resolution::StillWaiting(action) => assert_eq!(action.expires_at(), deadline),
            other => panic!("expected to keep waiting, got {other:?}"),
        }
    }

    #[test]
    fn each_proposal_needs_its_own_confirmation() {
        let now = Instant::now();
        assert_ne!(
            awaiting(json!({"a": 1}), now).id(),
            awaiting(json!({"a": 2}), now).id()
        );
    }

    #[test]
    fn approval_does_not_serve_another_tool() {
        let Decision::Approved(action) = evaluate(&FakeTool(Risk::Safe), json!({})) else {
            panic!("safe actions need no confirmation");
        };
        assert!(matches!(
            action.into_args_for("shell"),
            Err(ToolError::WrongTool { .. })
        ));
    }

    #[test]
    fn forbidden_action_is_never_approved() {
        let tool = FakeTool(Risk::Forbidden {
            reason: "teste".to_owned(),
        });
        assert!(matches!(
            evaluate(&tool, json!({})),
            Decision::Forbidden { .. }
        ));
    }

    #[test]
    fn only_the_exact_word_confirms() {
        let rules = ConfirmationRules::new(&["confirmo"]).unwrap();
        assert_eq!(rules.read("Confirmo."), Reply::Confirm);
        for spoken in ["sim", "tá", "", "hum", "eu acho que confirmo"] {
            assert_eq!(rules.read(spoken), Reply::Unrecognized, "{spoken}");
        }
        for spoken in ["Não", "cancela", "não confirmo"] {
            assert_eq!(rules.read(spoken), Reply::Cancel, "{spoken}");
        }
    }

    #[test]
    fn unsafe_confirmation_words_are_refused() {
        for words in [&[][..], &["sim"], &["Tá"], &["não"], &["?!"]] {
            assert!(ConfirmationRules::new(words).is_err(), "{words:?}");
        }
    }
}
