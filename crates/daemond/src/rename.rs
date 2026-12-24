use std::path::PathBuf;

use async_trait::async_trait;
use daemon_config::save_assistant_name;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
    wake::{NameConcern, assess_name},
};
use serde_json::{Value, json};

/// Changes the assistant's name in the user's configuration.
#[derive(Debug)]
pub struct RenameTool {
    pub config_file: PathBuf,
}

impl RenameTool {
    pub const NAME: &str = "rename_assistant";

    pub fn arguments(name: &str) -> Value {
        json!({ "name": name })
    }
}

#[async_trait]
impl Tool for RenameTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Changes the assistant's own name".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"],
                "additionalProperties": false,
            }),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        match args["name"].as_str() {
            Some(_) => Risk::Confirm {
                reason: "muda a forma de chamar o assistente".to_owned(),
            },
            None => Risk::Forbidden {
                reason: "o nome não foi informado".to_owned(),
            },
        }
    }

    fn describe(&self, args: &Value) -> String {
        let name = args["name"].as_str().unwrap_or_default();
        let warning = match assess_name(name) {
            Some(NameConcern::TooShort) => " É um nome curto, e posso acordar por engano.",
            Some(NameConcern::TooCommon) => {
                " É uma palavra comum, e posso acordar no meio de uma conversa."
            }
            None => "",
        };
        format!("Meu nome passará a ser {name}.{warning}")
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args = action.into_args_for(Self::NAME)?;
        let name = args["name"]
            .as_str()
            .ok_or_else(|| ToolError::InvalidArguments("falta o nome".to_owned()))?;
        let config = save_assistant_name(&self.config_file, name)
            .map_err(|error| ToolError::Failed(error.to_string()))?;
        Ok(ToolOutcome::Verified {
            data: json!({ "name": config.assistant.name }),
        })
    }
}
