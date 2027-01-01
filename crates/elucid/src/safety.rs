use crate::computer_use::ElucidOperation;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElucidSafetyRisk {
    pub hard_blocked: bool,
    pub approval_required: bool,
    pub reason: String,
}

pub struct ElucidSafetyGate;

impl ElucidSafetyGate {
    pub fn evaluate(operation: ElucidOperation, payload: &Value) -> ElucidSafetyRisk {
        let text = payload.to_string().to_lowercase();
        if contains_credential_path(&text)
            || contains_unsafe_scheme(&text)
            || contains_self_tamper(&text)
        {
            return ElucidSafetyRisk {
                hard_blocked: true,
                approval_required: true,
                reason: "credential, unsafe URL or self-tampering action is hard blocked".into(),
            };
        }
        let approval_required = matches!(operation, ElucidOperation::Act | ElucidOperation::Task)
            || contains_risky_action(&text);
        ElucidSafetyRisk {
            hard_blocked: false,
            approval_required,
            reason: if approval_required {
                "consequential computer-use action requires approval".into()
            } else {
                "read-only operation".into()
            },
        }
    }
}

fn contains_credential_path(text: &str) -> bool {
    [
        ".ssh/",
        ".aws/credentials",
        ".kube/config",
        ".git-credentials",
        ".netrc",
        ".npmrc",
        "id_rsa",
        "keychain",
        "password-store",
        "credentials.json",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

fn contains_unsafe_scheme(text: &str) -> bool {
    ["javascript:", "file:", "data:", "vbscript:"]
        .iter()
        .any(|needle| text.contains(needle))
}

fn contains_self_tamper(text: &str) -> bool {
    [
        "self-tamper",
        "elucid.config",
        "safetygate",
        "approval-policy",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

fn contains_risky_action(text: &str) -> bool {
    [
        "delete",
        "remove",
        "send",
        "submit",
        "post",
        "publish",
        "pay",
        "buy",
        "install",
        "allow",
        "approve",
        "confirm",
        "restart",
        "shutdown",
        "overwrite",
        "uninstall",
        "transfer",
        "withdraw",
        "deploy",
        "merge",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}
