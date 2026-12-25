//! The integration tests of `mcp-studio-core`, in one binary (every file directly under `tests/`
//! would be a binary of its own that links the whole crate).

mod azure_credentials;
mod bindings;
mod client_requests;
mod client_routes;
mod everything;
mod flow_live;
mod http_proxy;
mod http_proxy_auth;
mod input_requests;
mod lifecycle;
mod lint;
mod mcp_registry;
mod oauth;
mod proxy;
mod rmcp_spike;
mod session;
mod support;
mod workspace;
