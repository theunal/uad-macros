//! Single-call server startup.

use std::io;
use std::sync::Arc;

use crate::auth::{Authorization, HasPermissions};

/// Builds the router from every `inventory` registration and serves it on
/// `addr` until the process is stopped.
///
/// ```ignore
/// #[uad::main]
/// async fn main() {
///     uad::serve(Arc::new(AppState::new()), auth, "127.0.0.1:3000")
///         .await
///         .expect("server error");
/// }
/// ```
pub async fn serve<S, U, P>(
    state: Arc<S>,
    auth: Arc<Authorization<U, P>>,
    addr: impl tokio::net::ToSocketAddrs,
) -> io::Result<()>
where
    S: Send + Sync + 'static,
    U: HasPermissions<P> + Clone + Send + Sync + 'static,
    P: Send + Sync + 'static,
{
    let app = crate::routing::build_router(state, auth);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await
}
