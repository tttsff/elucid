use crate::computer_use::{NocaOperation, NocaOperationRequest, NocaRuntime};
use crate::{NocaControlPlane, NocaError};
use serde_json::{Value, json};

pub struct NocaMcpServer;

impl NocaMcpServer {
    pub fn handle_json_rpc(
        request: &Value,
        control: &mut NocaControlPlane,
        runtime: &dyn NocaRuntime,
    ) -> Value {
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            return json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}});
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        if id.is_null() {
            return Value::Null;
        }
        match method {
            "initialize" => json!({
                "jsonrpc":"2.0", "id":id,
                "result": {
                    "protocolVersion":"2024-11-05",
                    "capabilities":{"tools":{}},
                    "serverInfo":{"name":"elucid-noca","version":"0.1.0"}
                }
            }),
            "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
            "tools/list" => json!({
                "jsonrpc":"2.0", "id":id,
                "result":{"tools":[
                    {"name":"noca_look","description":"Read the current desktop"},
                    {"name":"noca_act","description":"Perform an approved computer-use action"},
                    {"name":"noca_check","description":"Check the desktop afterward"},
                    {"name":"noca_task","description":"Run an approved task"},
                    {"name":"noca_stop","description":"Stop the current task"}
                ]}
            }),
            "tools/call" => Self::call_tool(request, control, runtime),
            _ => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
            }
        }
    }

    fn call_tool(
        request: &Value,
        control: &mut NocaControlPlane,
        runtime: &dyn NocaRuntime,
    ) -> Value {
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let params = request.get("params").cloned().unwrap_or(json!({}));
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
        let task_id = arguments
            .get("taskId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let operation = match name {
            "noca_look" => NocaOperation::Look,
            "noca_act" => NocaOperation::Act,
            "noca_check" => NocaOperation::Check,
            "noca_task" => NocaOperation::Task,
            "noca_stop" => NocaOperation::Stop,
            _ => {
                return json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Missing tool name"}});
            }
        };
        let operation_request = NocaOperationRequest {
            operation,
            payload: arguments.get("payload").cloned().unwrap_or(json!({})),
        };
        match control.execute_computer_use(task_id, operation_request, runtime) {
            Ok(result) => {
                let mut response = json!({
                    "jsonrpc":"2.0", "id":id,
                    "result":{"ok":result.ok,"output":result.output,"error":result.error}
                });
                if matches!(operation, NocaOperation::Act | NocaOperation::Task) && result.ok {
                    response["result"]["observation"] =
                        json!("AFTER THE ACTION: desktop context checked");
                }
                response
            }
            Err(error) => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":error.to_string()}})
            }
        }
    }
}

impl From<NocaError> for Value {
    fn from(error: NocaError) -> Self {
        Value::String(error.to_string())
    }
}
