use crate::GatewayMessage;
use crate::ingest::authorized_bearer_value;
use http::{Request, Response, StatusCode};
use opentelemetry_proto::tonic::collector::trace::v1::{
    ExportTraceServiceRequest, ExportTraceServiceResponse,
    trace_service_server::{TraceService, TraceServiceServer},
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::Status;
use tonic::metadata::MetadataMap;
use tonic::transport::Server;
use tower::{Layer, Service};

const MAX_GRPC_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct GrpcState {
    pub(crate) token: Arc<str>,
    pub(crate) tx: mpsc::Sender<GatewayMessage>,
    pub(crate) allowed_hosts: Arc<Vec<String>>,
    pub(crate) allowed_origins: Arc<Vec<String>>,
}

#[derive(Clone)]
struct GrpcTraceService {
    state: GrpcState,
}

#[tonic::async_trait]
impl TraceService for GrpcTraceService {
    async fn export(
        &self,
        request: tonic::Request<ExportTraceServiceRequest>,
    ) -> Result<tonic::Response<ExportTraceServiceResponse>, Status> {
        if !metadata_authorized(request.metadata(), self.state.token.as_ref()) {
            return Err(Status::unauthenticated("missing or invalid session token"));
        }
        let message = request.into_inner();
        let value = serde_json::to_value(&message).map_err(|error| {
            Status::internal(format!("could not convert OTLP protobuf: {error}"))
        })?;
        self.state
            .tx
            .send(GatewayMessage::OtlpJson(value))
            .await
            .map_err(|_| Status::unavailable("engine evidence channel is closed"))?;
        Ok(tonic::Response::new(ExportTraceServiceResponse::default()))
    }
}

fn metadata_authorized(metadata: &MetadataMap, expected: &str) -> bool {
    metadata
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| authorized_bearer_value(value, expected))
}

pub(crate) fn spawn(
    listener: TcpListener,
    state: GrpcState,
    mut shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let policy = GrpcPolicy {
            allowed_hosts: Arc::clone(&state.allowed_hosts),
            allowed_origins: Arc::clone(&state.allowed_origins),
        };
        let service = TraceServiceServer::new(GrpcTraceService { state })
            .max_decoding_message_size(MAX_GRPC_MESSAGE_BYTES);
        let incoming = TcpListenerStream::new(listener);
        let result = Server::builder()
            .layer(policy)
            .add_service(service)
            .serve_with_incoming_shutdown(incoming, async move {
                // wait_for resolves immediately if shutdown is already true; changed()
                // would wait for another notification that never comes.
                let _ = shutdown.wait_for(|value| *value).await;
            })
            .await;
        if let Err(error) = result {
            eprintln!("engine: OTLP gRPC listener stopped with an error: {error}");
        }
    })
}

#[derive(Clone)]
struct GrpcPolicy {
    allowed_hosts: Arc<Vec<String>>,
    allowed_origins: Arc<Vec<String>>,
}

impl<S> Layer<S> for GrpcPolicy {
    type Service = GrpcPolicyService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        GrpcPolicyService {
            inner,
            allowed_hosts: Arc::clone(&self.allowed_hosts),
            allowed_origins: Arc::clone(&self.allowed_origins),
        }
    }
}

#[derive(Clone)]
struct GrpcPolicyService<S> {
    inner: S,
    allowed_hosts: Arc<Vec<String>>,
    allowed_origins: Arc<Vec<String>>,
}

impl<S> Service<Request<tonic::body::Body>> for GrpcPolicyService<S>
where
    S: Service<Request<tonic::body::Body>, Response = Response<tonic::body::Body>>
        + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
{
    type Response = Response<tonic::body::Body>;
    type Error = S::Error;
    type Future =
        Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send + 'static>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<tonic::body::Body>) -> Self::Future {
        if !request_allowed(&request, &self.allowed_hosts, &self.allowed_origins) {
            return Box::pin(async {
                Ok(
                    tonic::Status::permission_denied(
                        "forbidden by the loopback host/origin policy",
                    )
                    .into_http(),
                )
            });
        }
        let future = self.inner.call(request);
        Box::pin(future)
    }
}

fn request_allowed(
    request: &Request<tonic::body::Body>,
    allowed_hosts: &[String],
    allowed_origins: &[String],
) -> bool {
    let authority = request
        .uri()
        .authority()
        .map(|authority| authority.as_str())
        .or_else(|| {
            request
                .headers()
                .get("host")
                .and_then(|value| value.to_str().ok())
        });
    let host_allowed = authority.is_some_and(|host| {
        allowed_hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host.trim()))
    });
    if !host_allowed {
        return false;
    }
    match request
        .headers()
        .get("origin")
        .and_then(|value| value.to_str().ok())
    {
        Some(origin) => allowed_origins
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(origin.trim())),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::request_allowed;
    use http::Request;

    fn allowed(hosts: &[String], origins: &[String], uri: &str, origin: Option<&str>) -> bool {
        let mut request = Request::builder().uri(uri);
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        let request = request
            .body(tonic::body::Body::empty())
            .expect("synthetic request is valid");
        request_allowed(&request, hosts, origins)
    }

    #[test]
    fn loopback_authority_and_preview_origin_are_required_for_grpc() {
        let hosts = vec!["127.0.0.1:4317".to_owned(), "localhost:4317".to_owned()];
        let origins = vec!["http://127.0.0.1:8787".to_owned()];
        assert!(allowed(
            &hosts,
            &origins,
            "http://127.0.0.1:4317/Export",
            None
        ));
        assert!(allowed(
            &hosts,
            &origins,
            "http://localhost:4317/Export",
            Some("http://127.0.0.1:8787")
        ));
        assert!(!allowed(
            &hosts,
            &origins,
            "http://rebind.example/Export",
            None
        ));
        assert!(!allowed(
            &hosts,
            &origins,
            "http://127.0.0.1:4317/Export",
            Some("http://evil.example")
        ));
        assert!(!allowed(&hosts, &origins, "/Export", None));
    }
}
