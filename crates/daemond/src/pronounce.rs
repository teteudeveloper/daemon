use std::path::PathBuf;

use async_trait::async_trait;
use daemon_config::{save_pronunciation, valid_pronunciation};
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use serde_json::{Value, json};

/// Corrects how a term is spoken, in the user's dictionary.
#[derive(Debug)]
pub struct PronounceTool {
    pub dictionary: PathBuf,
}

impl PronounceTool {
    pub const NAME: &str = "correct_pronunciation";

    pub fn arguments(term: &str, spoken: &str) -> Value {
        json!({ "term": term, "spoken": spoken })
    }
}

fn read(args: &Value) -> Option<(&str, &str)> {
    let (term, spoken) = (args["term"].as_str()?, args["spoken"].as_str()?);
    valid_pronunciation(term, spoken).then_some((term, spoken))
}

#[async_trait]
impl Tool for PronounceTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Corrects how a name or foreign term is spoken".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "term": { "type": "string" },
                    "spoken": { "type": "string", "description": "Written as it sounds" },
                },
                "required": ["term", "spoken"],
                "additionalProperties": false,
            }),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        match read(args) {
            Some(_) => Risk::Confirm {
                reason: "muda a forma de falar".to_owned(),
            },
            None => Risk::Forbidden {
                reason: "a pronúncia só pode ter letras".to_owned(),
            },
        }
    }

    fn describe(&self, args: &Value) -> String {
        let (term, spoken) = read(args).unwrap_or_default();
        format!("Em vez de {term}, vou passar a dizer {spoken}.")
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args = action.into_args_for(Self::NAME)?;
        let (term, spoken) = read(&args)
            .ok_or_else(|| ToolError::InvalidArguments("falta o termo ou a pronúncia".into()))?;
        save_pronunciation(&self.dictionary, term, spoken)
            .map_err(|error| ToolError::Failed(error.to_string()))?;
        Ok(ToolOutcome::Verified {
            data: json!({ "summary": format!("Aprendi a dizer {term}.") }),
        })
    }
}
