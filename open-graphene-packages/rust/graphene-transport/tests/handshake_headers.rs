//! Headers given to a connection reach the node's opening handshake, on the first connection and
//! on every reconnect, as a gateway in front of a node that asks each connection for a token
//! needs them. The node played here keeps the `authorization` header of every handshake.

// tungstenite's handshake callback answers `Result<Response, ErrorResponse>`, whose error is a
// whole HTTP response by construction.
#![allow(clippy::result_large_err)]

use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use open_graphene_transport::{GrapheneSession, TransportError};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tungstenite::Message;
use tungstenite::handshake::server::{Request, Response};

const DATABASE: u64 = 2;
const TOKEN: &str = "Bearer the-attempts-token";

/// The `authorization` header of each handshake the node took, in order; `None` for a handshake
/// without one.
type Handshakes = Arc<Mutex<Vec<Option<String>>>>;

/// Starts the node and gives its address and the handshakes it takes.
async fn node() -> (String, Handshakes) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let handshakes: Handshakes = Arc::default();

    let kept = handshakes.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, kept.clone()));
        }
    });

    (format!("ws://{address}"), handshakes)
}

async fn serve(stream: tokio::net::TcpStream, handshakes: Handshakes) {
    let keep_authorization = |request: &Request, response: Response| {
        let authorization = request
            .headers()
            .get("authorization")
            .map(|value| value.to_str().unwrap().to_owned());
        handshakes.lock().unwrap().push(authorization);

        Ok(response)
    };
    let mut socket = tokio_tungstenite::accept_hdr_async(stream, keep_authorization)
        .await
        .unwrap();

    while let Some(Ok(Message::Text(text))) = socket.next().await {
        let request: Value = serde_json::from_str(&text).unwrap();
        let id = request["id"].clone();
        let api = request["params"][0].as_u64().unwrap();
        let method = request["params"][1].as_str().unwrap();

        let result = match (api, method) {
            (1, "login") => json!(true),
            (1, "database") => json!(DATABASE),
            (DATABASE, "get_chain_id") => json!("test-chain"),
            _ => {
                let refusal =
                    json!({ "id": id, "jsonrpc": "2.0", "error": { "message": "no such method" } });
                socket
                    .send(Message::Text(refusal.to_string()))
                    .await
                    .unwrap();
                continue;
            }
        };
        let answer = json!({ "id": id, "jsonrpc": "2.0", "result": result });
        socket
            .send(Message::Text(answer.to_string()))
            .await
            .unwrap();
    }
}

fn token_header() -> Vec<(String, String)> {
    vec![("authorization".to_owned(), TOKEN.to_owned())]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_headers_reach_the_first_handshake_and_every_reconnect() {
    let (url, handshakes) = node().await;

    let mut session = GrapheneSession::connect_with_headers(&url, &token_header())
        .await
        .unwrap();
    session.reconnect().await.unwrap();

    assert_eq!(session.chain_id(), "test-chain");
    assert_eq!(
        *handshakes.lock().unwrap(),
        vec![Some(TOKEN.to_owned()), Some(TOKEN.to_owned())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_connection_keeps_its_headers_for_its_owner_and_a_plain_one_has_none() {
    let (url, handshakes) = node().await;

    let with_token = GrapheneSession::connect_with_headers(&url, &token_header())
        .await
        .unwrap()
        .into_shared();
    let plain = GrapheneSession::connect(&url).await.unwrap().into_shared();

    assert_eq!(with_token.headers(), token_header().as_slice());
    assert!(plain.headers().is_empty());
    assert_eq!(
        *handshakes.lock().unwrap(),
        vec![Some(TOKEN.to_owned()), None]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_header_http_cannot_carry_is_refused_before_anything_is_sent() {
    let (url, handshakes) = node().await;
    let broken = vec![("authorization".to_owned(), "Bearer line\nbreak".to_owned())];

    let refused = GrapheneSession::connect_with_headers(&url, &broken).await;

    let Err(TransportError::WebSocket(message)) = refused else {
        panic!("the header is refused: {:?}", refused.map(|_| ()));
    };
    assert!(message.contains("\"authorization\""), "{message}");
    assert!(!message.contains("line"), "the value stays out: {message}");
    assert!(handshakes.lock().unwrap().is_empty());
}
