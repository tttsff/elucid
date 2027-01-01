//! Optional live check against a public server. Not run in CI.

use engine_mcp::{Connection, Limits, Transport};
use std::time::Duration;

#[tokio::test]
#[ignore = "needs the public network"]
async fn microsoft_learn_lists_and_searches_without_an_account() {
    let limits = Limits {
        connect: Duration::from_secs(20),
        list: Duration::from_secs(20),
        call: Duration::from_secs(30),
    };
    let transport = Transport::Http {
        url: "https://learn.microsoft.com/api/mcp".to_owned(),
    };
    let connection = Connection::open(&transport, &[], limits)
        .await
        .expect("connect");
    let listing = connection.list_tools().await.expect("list");
    assert!(
        listing
            .tools
            .iter()
            .any(|tool| tool.name == "microsoft_docs_search"),
        "{listing:?}"
    );
    let mut arguments = serde_json::Map::new();
    arguments.insert("query".to_owned(), serde_json::json!("MCP server"));
    let output = connection
        .call_tool("microsoft_docs_search", arguments, 800)
        .await
        .expect("search");
    assert!(!output.text.is_empty(), "{output:?}");
    eprintln!("{}", output.text);
    connection.close().await;
}
